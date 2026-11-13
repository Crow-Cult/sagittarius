//! Certificate and proposal verification with real BLAKE3 and Ed25519.

use proptest::prelude::*;
use sagittarius_testkit::TestNetwork;
use sagittarius_types::{
    BlockId, COMMITMENT_LTHASH, CertError, CertificateProof, Digest, EpochNumber, Height,
    ParentCertificate, Payload, ProposalError, ProtocolLimits, QuorumCertificate, Round,
    SignerBitmap, StateCertificate, StateClaim, StateStatement, Statement, TimeoutCertificate,
    TimeoutStatement, Timing, VerifiedTc, VoteStatement,
};

fn block_id(byte: u8) -> BlockId {
    BlockId::new(Digest::new([byte; 32]))
}

fn indices_with(net: &TestNetwork, power: u64) -> Vec<usize> {
    (0..net.len()).filter(|&i| net.power(i) == power).collect()
}

#[test]
fn one_heavy_validator_against_many_light_ones() {
    // W = 16, quorum = 16 - 15 / 3 = 11.
    let net = TestNetwork::new(&[1, 1, 1, 1, 1, 1, 10]);
    assert_eq!(net.set().quorum(), 11);
    let heavy = indices_with(&net, 10)[0];
    let light = indices_with(&net, 1);
    let verifier = net.cert_verifier();
    let view = Round::new(1);

    let all_light = net.qc(view, block_id(1), light.clone());
    assert_eq!(
        verifier.verify_qc(&all_light),
        Err(CertError::BelowQuorum {
            power: 6,
            quorum: 11
        })
    );
    let heavy_alone = net.qc(view, block_id(1), [heavy]);
    assert_eq!(
        verifier.verify_qc(&heavy_alone),
        Err(CertError::BelowQuorum {
            power: 10,
            quorum: 11
        })
    );
    let exact = net.qc(view, block_id(1), [heavy, light[0]]);
    assert_eq!(verifier.verify_qc(&exact).map(|q| q.power()), Ok(11));
}

#[test]
fn equal_weights_need_three_of_four() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let verifier = net.cert_verifier();
    assert!(
        verifier
            .verify_qc(&net.qc(Round::new(1), block_id(1), 0..3))
            .is_ok()
    );
    assert!(verifier.verify_tc(&net.tc(Round::new(1), 1..4)).is_ok());
    assert_eq!(
        verifier.verify_tc(&net.tc(Round::new(1), 0..2)),
        Err(CertError::BelowQuorum {
            power: 2,
            quorum: 3
        })
    );
}

#[test]
fn signatures_do_not_cross_chains() {
    let a = TestNetwork::new(&[1, 1, 1, 1]);
    let b = TestNetwork::with_params(
        &[1, 1, 1, 1],
        Timing {
            cap_ms: 60_000,
            ..Timing::DEFAULT
        },
        ProtocolLimits::DEFAULT,
    );
    assert_ne!(a.context(), b.context());
    let qc = a.full_qc(Round::new(1), block_id(1));
    assert!(a.cert_verifier().verify_qc(&qc).is_ok());
    assert_eq!(
        b.cert_verifier().verify_qc(&qc),
        Err(CertError::BadSignature { index: 0 })
    );
}

/// Signatures made over another epoch's statements do not certify anything in
/// this one, even under a certificate that claims this epoch: the epoch is
/// part of every signed statement (the reverse, a certificate that names
/// another epoch, is refused before any signature is checked). Verifying
/// under a second epoch's own validator set waits for M6.
#[test]
fn signatures_over_another_epoch_do_not_certify_this_one() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let verifier = net.cert_verifier();
    let other = EpochNumber::new(1);
    let all = SignerBitmap::from_indices(0..4, 4).unwrap();
    let sign_all = |statement: &dyn Fn(usize) -> sagittarius_types::SignatureBytes| {
        CertificateProof::Individual((0..4).map(statement).collect())
    };

    let (view, block) = (Round::new(3), block_id(5));
    let vote = VoteStatement {
        epoch: other,
        ..net.vote_statement(view, block)
    };
    let qc = QuorumCertificate {
        epoch: EpochNumber::ZERO,
        view,
        block_id: block,
        signers: all,
        proof: sign_all(&|i| vote.sign_with(net.signer(i))),
    };
    assert_eq!(
        verifier.verify_qc(&qc),
        Err(CertError::BadSignature { index: 0 })
    );
    assert!(verifier.verify_qc(&net.full_qc(view, block)).is_ok());

    let timeout = TimeoutStatement {
        epoch: other,
        ..net.timeout_statement(view)
    };
    let tc = TimeoutCertificate {
        epoch: EpochNumber::ZERO,
        view,
        signers: all,
        proof: sign_all(&|i| timeout.sign_with(net.signer(i))),
    };
    assert_eq!(
        verifier.verify_tc(&tc),
        Err(CertError::BadSignature { index: 0 })
    );
    assert!(verifier.verify_tc(&net.full_tc(view)).is_ok());

    let claim = StateClaim {
        height: Height::new(10),
        block_id: block,
        commitment: COMMITMENT_LTHASH,
        state_root: Digest::new([7; 32]),
        next_set_hash: None,
    };
    let state = |epoch| StateStatement {
        context: *net.context(),
        epoch,
        claim,
    };
    let cert = |epoch: EpochNumber| StateCertificate {
        epoch: EpochNumber::ZERO,
        claim,
        signers: all,
        proof: sign_all(&|i| state(epoch).sign_with(net.signer(i))),
    };
    assert_eq!(
        verifier.verify_state_cert(&cert(other)),
        Err(CertError::BadSignature { index: 0 })
    );
    assert!(verifier.verify_state_cert(&cert(EpochNumber::ZERO)).is_ok());
}

#[test]
fn tampered_certificates_are_rejected() {
    let net = TestNetwork::new(&[3, 1, 4, 1, 5]);
    let verifier = net.cert_verifier();
    let good = net.full_qc(Round::new(2), block_id(7));
    assert!(verifier.verify_qc(&good).is_ok());

    let mut flipped = good.clone();
    let CertificateProof::Individual(signatures) = &mut flipped.proof;
    let mut bytes = *signatures[3].as_bytes();
    bytes[0] ^= 1;
    signatures[3] = sagittarius_types::SignatureBytes::new(bytes);
    assert_eq!(
        verifier.verify_qc(&flipped),
        Err(CertError::BadSignature { index: 3 })
    );

    let mut wider = good;
    wider.signers = SignerBitmap::from_bits(wider.signers.bits() | 1 << 5);
    assert!(matches!(
        verifier.verify_qc(&wider),
        Err(CertError::Signers(_))
    ));
}

#[test]
fn proposals_validate_end_to_end() {
    let net = TestNetwork::new(&[1, 2, 3, 4]);
    let validator = net.block_validator();
    let genesis = net.genesis_parent();

    let b1 = net.block(
        &genesis,
        ParentCertificate::Genesis,
        Round::new(1),
        Payload::default(),
    );
    let leader1 = net.id(net.leader_index(Round::new(1)));
    let p1 = validator
        .validate_proposal(net.proposal(b1, None), &genesis, leader1)
        .unwrap();
    let parent = p1.block().as_parent();

    // View 2 timed out; the round-3 leader enters with TC_2 and QC_1.
    let qc1 = net.full_qc(Round::new(1), parent.id);
    let b2 = net.block(
        &parent,
        ParentCertificate::Quorum(qc1),
        Round::new(3),
        Payload::default(),
    );
    let leader3 = net.id(net.leader_index(Round::new(3)));
    let p2 = net.proposal(b2.clone(), Some(net.full_tc(Round::new(2))));
    let ok = validator.validate_proposal(p2, &parent, leader3).unwrap();
    assert_eq!(ok.entry_tc().map(VerifiedTc::view), Some(Round::new(2)));

    assert_eq!(
        validator.validate_proposal(net.proposal(b2, None), &parent, leader3),
        Err(ProposalError::MissingEntryEvidence)
    );
}

#[test]
fn fixture_chain_is_valid() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let chain = net.chain(5);
    assert_eq!(chain.len(), 5);
    for pair in chain.windows(2) {
        assert_eq!(pair[1].header().parent_id, pair[0].id());
        assert_eq!(pair[1].justify().block_id(), pair[0].id());
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn real_qc_verifies_exactly_at_quorum(
        powers in prop::collection::vec(1u64..=50, 1..=7),
        mask: u8,
    ) {
        let net = TestNetwork::new(&powers);
        let signers: Vec<usize> = (0..net.len()).filter(|i| mask & (1 << i) != 0).collect();
        let power: u128 = signers.iter().map(|&i| u128::from(net.power(i))).sum();
        let result = net.cert_verifier().verify_qc(&net.qc(Round::new(1), block_id(1), signers));
        prop_assert_eq!(result.is_ok(), power >= net.set().quorum());
    }
}
