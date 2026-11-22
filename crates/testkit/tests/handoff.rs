//! E6.4: the epoch handoff in the types (D-151, D-165 to D-168): the pinned
//! `EpochStart` certificate, certificates that do not cross epochs (the first
//! required case of the verification review), empty suffix blocks, and
//! commit proofs that bridge the suffix.

use sagittarius_testkit::TestNetwork;
use sagittarius_types::{
    BlockError, CertError, CommitProof, ConsensusMsg, Encode, EpochNumber, NewView,
    ParentCertificate, Payload, ProtocolLimits, Round, TimeoutMsg, ValidatedBlock, VerifiedParent,
    decode_exact, decode_exact_with,
};

const E0: EpochNumber = EpochNumber::ZERO;
const E1: EpochNumber = EpochNumber::new(1);
const E2: EpochNumber = EpochNumber::new(2);

fn net() -> TestNetwork {
    TestNetwork::v2(&[1, 2, 3, 4])
}

#[test]
fn epoch_start_has_one_encoding_and_never_names_epoch_0() {
    let cert = ParentCertificate::EpochStart(E1);
    let bytes = cert.to_canonical_bytes();
    let mut expected = vec![2];
    expected.extend_from_slice(&1u64.to_be_bytes());
    assert_eq!(bytes, expected);
    assert_eq!(
        decode_exact::<ParentCertificate>(&bytes, ProtocolLimits::DEFAULT.decode_limits()),
        Ok(cert.clone())
    );
    assert_eq!(cert.view(), Round::ZERO);
    // Epoch 0 starts at genesis, which has its own certificate.
    let mut zero = vec![2];
    zero.extend_from_slice(&0u64.to_be_bytes());
    assert!(
        decode_exact::<ParentCertificate>(&zero, ProtocolLimits::DEFAULT.decode_limits()).is_err()
    );
    // Truncated and trailing bytes are refused.
    assert!(
        decode_exact::<ParentCertificate>(&bytes[..8], ProtocolLimits::DEFAULT.decode_limits())
            .is_err()
    );
    let mut long = bytes.clone();
    long.push(0);
    assert!(
        decode_exact::<ParentCertificate>(&long, ProtocolLimits::DEFAULT.decode_limits()).is_err()
    );
    // NewView carries it, and the message names the epoch it belongs to.
    let msg = ConsensusMsg::NewView(NewView {
        view: Round::new(1),
        high_qc: cert,
    });
    let wire = net().wire();
    let encoded = msg.to_canonical_bytes();
    assert_eq!(
        decode_exact_with::<ConsensusMsg>(&encoded, &wire),
        Ok(msg.clone())
    );
    assert_eq!(msg.epoch(), Some(E1));
}

#[test]
fn epoch_start_verifies_only_at_its_own_epochs_root() {
    let net = net();
    let chain = net.epoch_chain(1_000);
    let root = chain[999].id();
    let other = chain[998].id();
    let e1 = net.validator_in(E1, root);
    let certs = e1.certs();
    assert_eq!(certs.root(), root);
    assert_eq!(
        certs.root_certificate(),
        VerifiedParent::EpochStart { root, epoch: E1 }
    );
    let start = ParentCertificate::EpochStart(E1);
    assert_eq!(
        certs.verify_parent(&start, &root),
        Ok(VerifiedParent::EpochStart { root, epoch: E1 })
    );
    assert!(certs.verify_parent(&start, &root).unwrap().is_root());
    // Not for another block, not another epoch's, and not genesis.
    assert_eq!(
        certs.verify_parent(&start, &other),
        Err(CertError::GenesisMismatch)
    );
    for cert in [
        ParentCertificate::EpochStart(E2),
        ParentCertificate::Genesis,
    ] {
        assert_eq!(
            certs.verify_parent(&cert, &root),
            Err(CertError::GenesisMismatch)
        );
        assert_eq!(
            certs.verify_certificate(&cert),
            Err(CertError::GenesisMismatch)
        );
    }
    // Epoch 0's verifier knows only genesis.
    let e0 = net.cert_verifier();
    assert_eq!(
        e0.verify_parent(&start, &root),
        Err(CertError::GenesisMismatch)
    );
    assert_eq!(
        e0.verify_certificate(&start),
        Err(CertError::GenesisMismatch)
    );
    assert!(e0.verify_certificate(&ParentCertificate::Genesis).is_ok());
    // A verifier for epoch 0 stays rooted at genesis, whatever it is given.
    let back = certs.for_epoch(&net.set_in(E0), root);
    assert_eq!(back.root(), net.genesis().genesis_id());
}

/// The first required case: a certificate, vote or timeout signed in one
/// epoch is refused in every other, by the same validators, whether its epoch
/// field is kept or rewritten.
#[test]
fn certificates_and_votes_do_not_cross_epochs() {
    let net = net();
    let chain = net.epoch_chain(1_001);
    let block = chain[1_000].id();
    let e0 = net.cert_verifier();
    let e1 = net.validator_in(E1, chain[999].id());
    let e1 = e1.certs();
    assert_eq!(chain[1_000].header().epoch, E1);
    let view = Round::new(7);
    let all = 0..net.len();

    for (signed_in, verifier, other) in [(E0, &e0, e1), (E1, e1, &e0)] {
        let qc = net.qc_in(signed_in, view, block, all.clone());
        let tc = net.tc_in(signed_in, view, all.clone());
        let vote = net.vote_in(signed_in, 0, view, block);
        let timeout = net.timeout_in(signed_in, 0, view);
        assert!(verifier.verify_qc(&qc).is_ok());
        assert!(verifier.verify_tc(&tc).is_ok());
        assert!(verifier.verify_vote(&vote).is_ok());
        assert!(verifier.verify_timeout(&timeout).is_ok());

        let wrong =
            |e: CertError| matches!(e, CertError::WrongEpoch { found, .. } if found == signed_in);
        assert!(wrong(other.verify_qc(&qc).unwrap_err()));
        assert!(wrong(other.verify_tc(&tc).unwrap_err()));
        assert!(wrong(other.verify_vote(&vote).unwrap_err()));
        assert!(wrong(other.verify_timeout(&timeout).unwrap_err()));
        assert!(
            other
                .verify_certificate(&ParentCertificate::Quorum(qc.clone()))
                .is_err()
        );

        // Relabelled to the other epoch, the signatures no longer verify.
        let target = other.set().epoch();
        let mut qc = qc;
        qc.epoch = target;
        assert!(matches!(
            other.verify_qc(&qc),
            Err(CertError::BadSignature { .. })
        ));
        let mut tc = tc;
        tc.epoch = target;
        assert!(matches!(
            other.verify_tc(&tc),
            Err(CertError::BadSignature { .. })
        ));
        let mut vote = vote;
        vote.epoch = target;
        assert!(matches!(
            other.verify_vote(&vote),
            Err(CertError::BadSignature { .. })
        ));
        let mut timeout = timeout;
        timeout.epoch = target;
        assert!(matches!(
            other.verify_timeout(&timeout),
            Err(CertError::BadSignature { .. })
        ));
    }

    // A message names its epoch, which the runtime routes by (D-151 B3).
    let timeout = net.timeout_in(E1, 0, view);
    let msg = ConsensusMsg::Timeout(TimeoutMsg {
        timeout,
        high_qc: ParentCertificate::EpochStart(E1),
    });
    assert_eq!(msg.epoch(), Some(E1));
    let vote = ConsensusMsg::Vote(net.vote_in(E0, 0, view, block));
    assert_eq!(vote.epoch(), Some(E0));
}

#[test]
fn an_epoch_starts_on_its_root_and_suffix_blocks_are_empty() {
    let net = net();
    let chain = net.epoch_chain(1_002);
    // The first block of epoch 1 extends the closing block, justified by
    // `EpochStart(1)` and ranked as view 0, so its round is from 1.
    let first = &chain[1_000];
    assert_eq!(first.header().epoch, E1);
    assert_eq!(first.header().justify, ParentCertificate::EpochStart(E1));
    assert_eq!(first.round(), Round::new(1));
    assert_eq!(first.header().parent_id, chain[999].id());

    // Epoch 0's validator: blocks above the boundary carry no payload.
    let e0 = net.block_validator();
    assert_eq!(e0.boundary(), Some(sagittarius_types::Height::new(1_000)));
    assert_eq!(
        net.validator_in(E1, chain[999].id()).boundary(),
        Some(sagittarius_types::Height::new(2_000))
    );
    let closing = chain[999].as_parent();
    let qc = ParentCertificate::Quorum(net.qc_in(E0, closing.round, closing.id, 0..net.len()));
    let suffix = |payload: Payload| {
        let mut block = net.block(
            &closing,
            qc.clone(),
            Round::new(closing.round.get() + 1),
            payload,
        );
        block.header.epoch = E0;
        block
    };
    assert!(matches!(
        e0.validate_block(suffix(Payload::new(vec![vec![1]])), &closing),
        Err(BlockError::SuffixPayload { .. })
    ));
    let empty = e0
        .validate_block(suffix(Payload::new(Vec::new())), &closing)
        .expect("an empty suffix block is valid");
    // And above it too.
    let parent = empty.as_parent();
    let qc2 = ParentCertificate::Quorum(net.qc_in(E0, parent.round, parent.id, 0..net.len()));
    let mut deeper = net.block(
        &parent,
        qc2,
        Round::new(parent.round.get() + 1),
        Payload::new(vec![vec![2]]),
    );
    deeper.header.epoch = E0;
    assert!(matches!(
        e0.validate_block(deeper, &parent),
        Err(BlockError::SuffixPayload { .. })
    ));
    // The closing block itself carries a payload; epoch 1's first block,
    // relabelled to epoch 0, is not a suffix block of epoch 0.
    assert!(!chain[999].payload().transactions().is_empty());
    let mut stray = first.to_block();
    stray.header.epoch = E0;
    assert_eq!(
        e0.validate_block(stray, &closing).unwrap_err(),
        BlockError::Justify(CertError::GenesisMismatch)
    );
    // Version 1 chains have no boundary.
    assert_eq!(TestNetwork::new(&[1]).block_validator().boundary(), None);
}

/// D-168: when the commit tip is a suffix block above the boundary, the
/// proof carries the suffix between the closing block and it.
#[test]
fn a_commit_proof_bridges_the_suffix() {
    let net = net();
    let chain = net.epoch_chain(1_000);
    let e0 = net.block_validator();
    let certs = e0.certs();
    let closing = chain[999].clone();
    // Two empty suffix blocks: 1,001 then 1,002, consecutive views.
    let mut parent = closing.as_parent();
    let mut suffix: Vec<ValidatedBlock> = Vec::new();
    for _ in 0..2 {
        let justify =
            ParentCertificate::Quorum(net.qc_in(E0, parent.round, parent.id, 0..net.len()));
        let mut block = net.block(
            &parent,
            justify,
            Round::new(parent.round.get() + 1),
            Payload::new(Vec::new()),
        );
        block.header.epoch = E0;
        let block = e0.validate_block(block, &parent).unwrap();
        parent = block.as_parent();
        suffix.push(block);
    }
    let qc = |b: &ValidatedBlock| {
        certs
            .verify_qc(&net.qc_in(E0, b.round(), b.id(), 0..net.len()))
            .unwrap()
    };
    // 1,001 committed by 1,002 and its QC: the bridge is [1,001].
    let proof = CommitProof {
        tip_qc: qc(&suffix[0]),
        child: suffix[1].clone(),
        child_qc: qc(&suffix[1]),
        bridge: vec![suffix[0].clone()],
    };
    assert!(proof.proves(&closing.id()));
    assert!(!proof.proves(&chain[998].id()));
    assert!(!proof.proves(&suffix[0].id()));
    // Without the bridge it proves the suffix block, not the closing one.
    let plain = CommitProof {
        bridge: Vec::new(),
        ..proof.clone()
    };
    assert!(plain.proves(&suffix[0].id()));
    assert!(!plain.proves(&closing.id()));
    // A bridge that does not link is no proof.
    let broken = CommitProof {
        bridge: vec![suffix[1].clone()],
        ..proof
    };
    assert!(!broken.proves(&closing.id()));
}
