//! Recomputes the golden vectors in `vectors/v0.txt` and `vectors/v2.txt`,
//! which an independent Python implementation (`tools/vectors/gen.py`)
//! generates from the spec.

use sagittarius_config::GenesisConfig;
use sagittarius_crypto::{Blake3Hasher, Ed25519Verifier, digest};
use sagittarius_execution::{Body, BodyLimits, KvState, Op, Receipt};
use sagittarius_testkit::{TestNetwork, signer};
use sagittarius_types::{
    COMMITMENT_LTHASH, ConsensusMsg, Domain, Encode, EpochNumber, Executor, Height,
    JournalSequence, NewView, ParentCertificate, Payload, ProposalStatement, ProtocolLimits,
    RequestId, Round, SnapshotRequest, SnapshotResponse, StateClaim, StateStatement, StateVote,
    SyncKind, SyncRequest, SyncResponse, TimeoutMsg, Transaction, Wire, account_id,
    decode_exact_with, genesis_header,
};

const VECTORS: &str = include_str!("vectors/v0.txt");

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// Follows `gen.py` step for step, so the two can be read side by side.
#[allow(clippy::too_many_lines)]
fn compute() -> Vec<(&'static str, Vec<u8>)> {
    let mut out: Vec<(&'static str, Vec<u8>)> = Vec::new();
    let mut emit = |name, value: &[u8]| out.push((name, value.to_vec()));

    let net = TestNetwork::new(&[1, 2, 3, 4]);
    let genesis = net.genesis();
    let context = net.context();
    emit("genesis_config", &genesis.config().to_bytes());
    emit("chain_id", genesis.chain_id().as_bytes());
    emit("context", &context.to_canonical_bytes());
    emit("validator_set_hash", genesis.set_hash().as_bytes());
    emit(
        "genesis_header",
        &genesis_header(&Blake3Hasher, context).to_canonical_bytes(),
    );
    emit("genesis_id", genesis.genesis_id().as_bytes());

    let tx = Transaction::sign(&signer(9), context, 1, b"hello".to_vec());
    let verified = tx
        .clone()
        .verify(context, genesis.limits(), &Blake3Hasher, &Ed25519Verifier)
        .expect("vector transaction verifies");
    let tx_bytes = tx.to_canonical_bytes();
    emit("tx", &tx_bytes);
    emit("tx_id", verified.id().as_bytes());
    emit(
        "tx_account_id",
        account_id(&Blake3Hasher, &tx.sender).as_bytes(),
    );

    let payload = Payload::new(vec![tx_bytes]);
    emit("payload", &payload.to_canonical_bytes());
    emit("payload_hash", payload.hash(&Blake3Hasher).as_bytes());
    let gossip = payload.clone();

    let validator = net.block_validator();
    let genesis_parent = net.genesis_parent();
    let round1 = Round::new(1);
    let block1 = net.block(&genesis_parent, ParentCertificate::Genesis, round1, payload);
    let proposal1 = net.proposal(block1.clone(), None);
    let validated1 = validator
        .validate_proposal(proposal1, &genesis_parent, net.id(net.leader_index(round1)))
        .expect("block 1 is a valid proposal");
    let block1_id = validated1.block().id();
    emit("block1_header", &block1.header.to_canonical_bytes());
    emit("block1_id", block1_id.as_bytes());
    emit("block1", &block1.to_canonical_bytes());

    let vote_statement = net.vote_statement(round1, block1_id).to_canonical_bytes();
    let vote = net.vote(0, round1, block1_id);
    let qc1 = net.full_qc(round1, block1_id);
    emit("vote_statement", &vote_statement);
    emit(
        "vote_digest",
        digest(Domain::VoteSignature, &vote_statement).as_bytes(),
    );
    emit("vote_signature", vote.signature.as_bytes());
    emit("vote", &vote.to_canonical_bytes());
    emit("qc1", &qc1.to_canonical_bytes());

    let round2 = Round::new(2);
    let timeout_statement = net.timeout_statement(round2).to_canonical_bytes();
    let timeout = net.timeout(0, round2);
    let tc2 = net.full_tc(round2);
    emit("timeout_statement", &timeout_statement);
    emit(
        "timeout_digest",
        digest(Domain::TimeoutSignature, &timeout_statement).as_bytes(),
    );
    emit("timeout", &timeout.to_canonical_bytes());
    emit("tc2", &tc2.to_canonical_bytes());

    let round3 = Round::new(3);
    let parent1 = validated1.block().as_parent();
    let block2 = net.block(
        &parent1,
        ParentCertificate::Quorum(qc1.clone()),
        round3,
        Payload::default(),
    );
    let proposal = net.proposal(block2.clone(), Some(tc2.clone()));
    let validated2 = validator
        .validate_proposal(proposal.clone(), &parent1, net.id(net.leader_index(round3)))
        .expect("block 2 is a valid proposal");
    let block2_id = validated2.block().id();
    let proposal_statement = ProposalStatement {
        context: *context,
        epoch: EpochNumber::ZERO,
        round: round3,
        block_id: block2_id,
    }
    .to_canonical_bytes();
    emit("block2_header", &block2.header.to_canonical_bytes());
    emit("block2_id", block2_id.as_bytes());
    emit("proposal_statement", &proposal_statement);
    emit(
        "proposal_digest",
        digest(Domain::ProposalSignature, &proposal_statement).as_bytes(),
    );
    emit("proposal_signature", proposal.signature.as_bytes());
    emit("proposal", &proposal.to_canonical_bytes());

    let new_view = NewView {
        view: round3,
        high_qc: ParentCertificate::Quorum(qc1.clone()),
    };
    let sync_committed = SyncRequest {
        request_id: RequestId::new(7),
        kind: SyncKind::Committed {
            from_height: Height::new(1),
            max: 2,
        },
    };
    let sync_ancestors = SyncRequest {
        request_id: RequestId::new(8),
        kind: SyncKind::Ancestors {
            block_id: block2_id,
            max: 2,
        },
    };
    let sync_response = SyncResponse {
        request_id: RequestId::new(7),
        blocks: vec![block1],
        tip_qc: Some(qc1.clone()),
        certificates: Vec::new(),
    };
    emit("new_view", &new_view.to_canonical_bytes());
    emit(
        "sync_request_committed",
        &sync_committed.to_canonical_bytes(),
    );
    emit(
        "sync_request_ancestors",
        &sync_ancestors.to_canonical_bytes(),
    );
    emit("sync_response", &sync_response.to_canonical_bytes());

    let messages = [
        ("msg_proposal", ConsensusMsg::Proposal(Box::new(proposal))),
        ("msg_vote", ConsensusMsg::Vote(vote)),
        (
            "msg_timeout",
            ConsensusMsg::Timeout(TimeoutMsg {
                timeout,
                high_qc: ParentCertificate::Quorum(qc1),
            }),
        ),
        (
            "msg_timeout_certificate",
            ConsensusMsg::TimeoutCertificate(tc2),
        ),
        ("msg_new_view", ConsensusMsg::NewView(new_view)),
        (
            "msg_sync_request",
            ConsensusMsg::SyncRequest(sync_committed),
        ),
        (
            "msg_sync_response",
            ConsensusMsg::SyncResponse(sync_response),
        ),
        // D-87: transaction gossip reuses the payload encoding.
        ("msg_transactions", ConsensusMsg::Transactions(gossip)),
    ];
    for (name, message) in messages {
        let bytes = message.to_canonical_bytes();
        assert_eq!(
            decode_exact_with::<ConsensusMsg>(&bytes, &Wire::DEFAULT),
            Ok(message),
            "{name} round-trips"
        );
        emit(name, &bytes);
    }

    let leaders: Vec<u8> = (1..=32)
        .map(|v| u8::try_from(net.leader_index(Round::new(v))).unwrap())
        .collect();
    emit("leader_indices_v1_v32", &leaders);
    // Leader reputation (D-104): the sample among a subset.
    for (name, mask) in [
        ("leader_among_without_0_v1_v32", [false, true, true, true]),
        ("leader_among_1_3_v1_v32", [false, true, false, true]),
    ] {
        let among: Vec<u8> = (1..=32)
            .map(|v| {
                let chosen = net.genesis().leader_among(Round::new(v), &mask).unwrap();
                u8::try_from(net.set().index_of(&chosen.id()).unwrap()).unwrap()
            })
            .collect();
        emit(name, &among);
    }

    // Toy executor (D-52): body, transaction, receipts, state root.
    let body = Body::new(vec![
        Op::Put {
            key: b"a".to_vec(),
            value: b"xy".to_vec(),
        },
        Op::Delete { key: b"b".to_vec() },
    ]);
    let body_bytes = body.to_canonical_bytes();
    assert_eq!(
        Body::decode(&body_bytes, &BodyLimits::DEFAULT),
        Ok(body.clone())
    );
    let exec_tx = Transaction::sign(&signer(9), context, 0, body_bytes.clone());
    emit("exec_body", &body_bytes);
    emit("exec_tx", &exec_tx.to_canonical_bytes());
    for (name, receipt) in [
        ("exec_receipt_applied", Receipt::Applied),
        (
            "exec_receipt_stale",
            Receipt::StaleNonce {
                expected: 2,
                got: 1,
            },
        ),
        (
            "exec_receipt_gapped",
            Receipt::GappedNonce {
                expected: 1,
                got: 5,
            },
        ),
        ("exec_receipt_bad_signature", Receipt::BadSignature),
        ("exec_receipt_malformed", Receipt::Malformed),
    ] {
        emit(name, &receipt.to_bytes());
    }
    let account = account_id(&Blake3Hasher, &exec_tx.sender);
    let mut state = KvState::default();
    state.advance_nonce(&Blake3Hasher, account);
    state.apply(&Blake3Hasher, account, body.ops);
    let height = Height::new(1);
    emit(
        "exec_state_root_preimage",
        &state.root_preimage(height, &block1_id),
    );
    emit(
        "exec_state_root",
        state.root(&Blake3Hasher, height, &block1_id).as_bytes(),
    );
    emit("exec_state_snapshot", &state.to_bytes());
    let snapshot = sagittarius_types::ExecutorSnapshot {
        height,
        block_id: block1_id,
        state_root: state.root(&Blake3Hasher, height, &block1_id),
        state: state.to_bytes(),
    };
    emit("exec_snapshot", &snapshot.to_bytes());

    // Transport (D-75).
    let noise_key = [0x42u8; 32];
    emit(
        "net_prologue",
        &sagittarius_network::identity::prologue(context),
    );
    emit(
        "net_identity_statement",
        &sagittarius_network::identity::statement(context, &noise_key),
    );
    let identity = sagittarius_network::Identity::sign(&signer(1), context, &noise_key);
    emit("net_identity", &identity.to_bytes());

    // Storage (D-78, D-79).
    emit(
        "store_manifest",
        sagittarius_storage::dir::manifest(context).as_bytes(),
    );
    emit(
        "store_journal_frame",
        &sagittarius_storage::journal::encode_frame(
            JournalSequence::new(7),
            b"sagittarius journal",
        ),
    );

    // State certificates (D-127 to D-129).
    let claim = StateClaim {
        height: Height::new(10),
        block_id: block1_id,
        commitment: COMMITMENT_LTHASH,
        state_root: snapshot.state_root,
        next_set_hash: None,
    };
    let statement = StateStatement {
        context: *context,
        epoch: EpochNumber::ZERO,
        claim,
    };
    let certs = net.genesis().cert_verifier(&Ed25519Verifier);
    let votes: Vec<_> = (0..net.len())
        .map(|i| StateVote::sign(net.signer(i), *context, EpochNumber::ZERO, claim, net.id(i)))
        .collect();
    let verified: Vec<_> = votes
        .iter()
        .map(|v| certs.verify_state_vote(v).expect("state vote verifies"))
        .collect();
    let cert = certs
        .assemble_state_cert(&verified)
        .expect("a full certificate");
    certs
        .verify_state_cert(cert.cert())
        .expect("certificate verifies");
    emit("state_statement", &statement.to_canonical_bytes());
    emit(
        "state_digest",
        digest(Domain::StateSignature, &statement.to_canonical_bytes()).as_bytes(),
    );
    emit("state_vote", &votes[0].to_canonical_bytes());
    emit("state_certificate", &cert.cert().to_canonical_bytes());
    for (name, message) in [
        ("msg_state_vote", ConsensusMsg::StateVote(votes[0])),
        (
            "msg_snapshot_request",
            ConsensusMsg::SnapshotRequest(SnapshotRequest {
                request_id: RequestId::new(4),
                above: Height::new(1_000),
                epoch: None,
            }),
        ),
        (
            "msg_snapshot_response_none",
            ConsensusMsg::SnapshotResponse(SnapshotResponse {
                request_id: RequestId::new(4),
                offer: None,
            }),
        ),
    ] {
        let bytes = message.to_canonical_bytes();
        assert_eq!(
            decode_exact_with::<ConsensusMsg>(&bytes, &Wire::DEFAULT),
            Ok(message),
            "{name} round-trips"
        );
        emit(name, &bytes);
    }
    out
}

#[test]
fn rust_matches_independent_python_vectors() {
    let expected: Vec<(&str, &str)> = VECTORS
        .lines()
        .filter(|line| !line.starts_with('#') && !line.is_empty())
        .map(|line| line.split_once(' ').expect("`name hex` line"))
        .collect();
    let actual = compute();

    let expected_names: Vec<&str> = expected.iter().map(|(name, _)| *name).collect();
    let actual_names: Vec<&str> = actual.iter().map(|(name, _)| *name).collect();
    assert_eq!(actual_names, expected_names, "vector names and order");

    for ((name, want), (_, got)) in expected.iter().zip(&actual) {
        assert_eq!(&hex(got), want, "vector {name}");
    }
}

/// Decodes bytes as one wire type and encodes the value again.
type Reencode<'a> = dyn Fn(&[u8]) -> Option<Vec<u8>> + 'a;

/// Every single-byte change to `bytes` either fails to decode or decodes to a
/// value whose encoding is exactly the changed bytes, and an appended byte is
/// refused: the wire type has one encoding per value.
fn assert_one_encoding(
    name: &str,
    bytes: &[u8],
    decode: impl Fn(&[u8]) -> Option<Vec<u8>>,
) -> usize {
    assert_eq!(decode(bytes).as_deref(), Some(bytes), "{name} round-trips");
    let mut decoded = 0;
    for i in 0..bytes.len() {
        for value in [
            bytes[i] ^ 1,
            bytes[i] ^ 0x80,
            0,
            0xff,
            bytes[i].wrapping_add(1),
        ] {
            if value == bytes[i] {
                continue;
            }
            let mut changed = bytes.to_vec();
            changed[i] = value;
            if let Some(again) = decode(&changed) {
                decoded += 1;
                assert_eq!(
                    again, changed,
                    "{name}: byte {i} set to {value:#04x} decodes to another encoding"
                );
            }
        }
    }
    let mut longer = bytes.to_vec();
    longer.push(0);
    assert!(decode(&longer).is_none(), "{name} accepts a trailing byte");
    decoded
}

/// The matrix's "alternate encodings" and "trailing bytes" for the composite
/// wire types: every message, the transaction envelope, the genesis
/// configuration, and the toy executor's bodies and receipts.
#[test]
fn every_golden_encoding_is_the_only_encoding_of_its_value() {
    let limits = ProtocolLimits::DEFAULT;
    let mut checked = 0;
    let mut decoded = 0;
    for line in VECTORS
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
    {
        let (name, value) = line.split_once(' ').expect("`name hex` line");
        let bytes: Vec<u8> = (0..value.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&value[i..i + 2], 16).unwrap())
            .collect();
        let decode: Box<Reencode<'_>> = match name {
            n if n.starts_with("msg_") => Box::new(|b: &[u8]| {
                decode_exact_with::<ConsensusMsg>(b, &Wire::new(0, limits))
                    .ok()
                    .map(|m| m.to_canonical_bytes())
            }),
            "tx" | "exec_tx" => Box::new(|b: &[u8]| {
                Transaction::decode_entry(b, &limits)
                    .ok()
                    .map(|t| t.to_canonical_bytes())
            }),
            "genesis_config" => {
                Box::new(|b: &[u8]| GenesisConfig::from_bytes(b).ok().map(|g| g.to_bytes()))
            }
            "exec_body" => Box::new(|b: &[u8]| {
                Body::decode(b, &BodyLimits::DEFAULT)
                    .ok()
                    .map(|body| body.to_canonical_bytes())
            }),
            n if n.starts_with("exec_receipt_") => {
                Box::new(|b: &[u8]| Receipt::from_bytes(b).ok().map(Receipt::to_bytes))
            }
            _ => continue,
        };
        decoded += assert_one_encoding(name, &bytes, decode);
        checked += 1;
    }
    // 11 messages, 2 transactions, genesis, a body, 5 receipts.
    assert_eq!(checked, 20);
    assert!(
        decoded > 10_000,
        "the changes reach decodable inputs: {decoded}"
    );
}

const VECTORS_V2: &str = include_str!("vectors/v2.txt");

/// Follows `gen.py`'s `build_v2` step for step (D-154 to D-160).
#[allow(clippy::too_many_lines)]
fn compute_v2() -> Vec<(&'static str, Vec<u8>)> {
    use sagittarius_types::{
        EpochRecord, Millis, SetChange, SetChangeStatement, SignerBitmap, Statement, ValidatorEntry,
    };
    let mut out: Vec<(&'static str, Vec<u8>)> = Vec::new();
    let mut emit = |name, value: &[u8]| out.push((name, value.to_vec()));

    let net = TestNetwork::with_version(
        &[1, 2, 3, 4],
        sagittarius_types::Timing::DEFAULT,
        ProtocolLimits::DEFAULT,
        sagittarius_config::Application::KeyValue,
        Some(2),
    );
    let genesis = net.genesis();
    let context = net.context();
    let wire = net.wire();
    emit("genesis_config", &genesis.config().to_bytes());
    emit("chain_id", genesis.chain_id().as_bytes());
    emit("context", &context.to_canonical_bytes());
    emit(
        "genesis_header",
        &genesis_header(&Blake3Hasher, context).to_canonical_bytes(),
    );
    emit("genesis_id", genesis.genesis_id().as_bytes());

    let tx = Transaction::sign(&signer(9), context, 1, b"hello".to_vec());
    let tx_bytes = tx.to_canonical_bytes();
    let tx_entry = Transaction::to_entry(&tx_bytes, context);
    emit("tx", &tx_bytes);
    emit("tx_id", tx.id(&Blake3Hasher, context).as_bytes());
    emit("tx_entry", &tx_entry);

    let entries: Vec<ValidatorEntry> = net
        .set()
        .validators()
        .iter()
        .map(|v| ValidatorEntry {
            id: v.id(),
            public_key: *v.public_key(),
            voting_power: v.voting_power(),
        })
        .collect();
    let unsigned = SetChange {
        next_epoch: EpochNumber::new(1),
        validators: entries.clone(),
        signers: SignerBitmap::from_indices([0, 1, 2], net.len()).unwrap(),
        signatures: Vec::new(),
    };
    let entries_v2 = entries.clone();
    let statement: SetChangeStatement =
        unsigned.statement(*context, EpochNumber::ZERO, &Blake3Hasher);
    let change = SetChange {
        signatures: (0..3).map(|i| statement.sign_with(net.signer(i))).collect(),
        ..unsigned
    };
    let change_bytes = change.to_canonical_bytes();
    let mut change_entry = vec![sagittarius_types::ENTRY_SET_CHANGE];
    change_entry.extend_from_slice(&change_bytes);
    emit("set_change_statement", &statement.to_canonical_bytes());
    emit(
        "set_change_digest",
        digest(Domain::SetChangeSignature, &statement.to_canonical_bytes()).as_bytes(),
    );
    emit("set_change", &change_bytes);
    emit("set_change_entry", &change_entry);
    // E6.5 (D-173): the same change gossiped between nodes.
    let gossip = ConsensusMsg::SetChange(change.clone());
    let bytes = gossip.to_canonical_bytes();
    assert_eq!(decode_exact_with::<ConsensusMsg>(&bytes, &wire), Ok(gossip));
    emit("msg_set_change", &bytes);

    let payload = Payload::new(vec![tx_entry, change_entry]);
    emit("payload", &payload.to_canonical_bytes());
    emit("payload_hash", payload.hash(&Blake3Hasher).as_bytes());

    let parent = net.genesis_parent();
    let block1 = net.block_at(
        &parent,
        ParentCertificate::Genesis,
        Round::new(1),
        payload,
        Millis::new(1_800_000_000_000),
    );
    let validated1 = net
        .block_validator()
        .validate_block(block1.clone(), &parent)
        .expect("block 1 is valid");
    let block1_id = validated1.id();
    emit("block1_header", &block1.header.to_canonical_bytes());
    emit("block1_id", block1_id.as_bytes());
    emit("block1", &block1.to_canonical_bytes());
    let proposal = ConsensusMsg::Proposal(Box::new(net.proposal(block1, None)));
    let bytes = proposal.to_canonical_bytes();
    assert_eq!(
        decode_exact_with::<ConsensusMsg>(&bytes, &wire),
        Ok(proposal)
    );
    emit("msg_proposal", &bytes);

    let closed = EpochRecord {
        closing: Some(block1_id),
        ..EpochRecord::open(EpochNumber::ZERO, 1_000, entries.clone())
    };
    emit("epoch0_record", &closed.to_canonical_bytes());
    emit(
        "epoch1_record",
        &EpochRecord::open(EpochNumber::new(1), 1_000, entries).to_canonical_bytes(),
    );

    // D-166: epoch 1's first block on its root (block 1 stands in for it).
    let epoch_start = ParentCertificate::EpochStart(EpochNumber::new(1));
    let header = sagittarius_types::BlockHeader {
        parent_id: block1_id,
        height: Height::new(1_001),
        round: Round::new(1),
        epoch: EpochNumber::new(1),
        timestamp: Some(Millis::new(1_800_000_000_001)),
        proposer: net.id(net.leader_index(Round::new(1))),
        payload_hash: Payload::new(Vec::new()).hash(&Blake3Hasher),
        justify: epoch_start.clone(),
    };
    emit("epoch_start_cert", &epoch_start.to_canonical_bytes());
    emit("epoch1_first_header", &header.to_canonical_bytes());
    emit(
        "epoch1_first_id",
        header.id(&Blake3Hasher, net.context()).as_bytes(),
    );
    let new_view = ConsensusMsg::NewView(sagittarius_types::NewView {
        view: Round::new(1),
        high_qc: epoch_start,
    });
    let bytes = new_view.to_canonical_bytes();
    assert_eq!(
        decode_exact_with::<ConsensusMsg>(&bytes, &wire),
        Ok(new_view)
    );
    emit("msg_new_view_epoch_start", &bytes);

    let next_set = genesis.unchanged_next_set_hash(Height::new(1_000));
    assert_eq!(next_set, Some(statement.set_hash));
    for (name_statement, name_vote, height, next_set_hash) in [
        ("state_statement_990", "msg_state_vote_990", 990, None),
        (
            "state_statement_1000",
            "msg_state_vote_1000",
            1_000,
            next_set,
        ),
    ] {
        let claim = StateClaim {
            height: Height::new(height),
            block_id: block1_id,
            commitment: COMMITMENT_LTHASH,
            state_root: sagittarius_types::Digest::new([0x33; 32]),
            next_set_hash,
        };
        assert!(claim.fits(&wire));
        let statement = StateStatement {
            context: *context,
            epoch: EpochNumber::ZERO,
            claim,
        };
        let vote = ConsensusMsg::StateVote(StateVote::sign(
            net.signer(0),
            *context,
            EpochNumber::ZERO,
            claim,
            net.id(0),
        ));
        let bytes = vote.to_canonical_bytes();
        assert_eq!(decode_exact_with::<ConsensusMsg>(&bytes, &wire), Ok(vote));
        emit(name_statement, &statement.to_canonical_bytes());
        emit(name_vote, &bytes);
    }

    // E6.4 (D-171): the boundary certificate, the epoch link, and a version
    // 2 snapshot request.
    let boundary = StateClaim {
        height: Height::new(1_000),
        block_id: block1_id,
        commitment: COMMITMENT_LTHASH,
        state_root: sagittarius_types::Digest::new([0x33; 32]),
        next_set_hash: next_set,
    };
    let certs = genesis.cert_verifier(&Ed25519Verifier);
    let votes: Vec<_> = (0..net.len())
        .map(|i| {
            certs
                .verify_state_vote(&StateVote::sign(
                    net.signer(i),
                    *context,
                    EpochNumber::ZERO,
                    boundary,
                    net.id(i),
                ))
                .expect("state vote verifies")
        })
        .collect();
    let cert = certs
        .assemble_state_cert(&votes)
        .expect("a full certificate");
    emit(
        "boundary_certificate_1000",
        &cert.cert().to_canonical_bytes(),
    );
    let link = sagittarius_types::EpochLink {
        certificate: cert.cert().clone(),
        validators: net.entries(),
    };
    emit("epoch_link_0", &link.to_canonical_bytes());
    let request = ConsensusMsg::SnapshotRequest(sagittarius_types::SnapshotRequest {
        request_id: RequestId::new(4),
        above: Height::new(1_000),
        epoch: Some(EpochNumber::ZERO),
    });
    let bytes = request.to_canonical_bytes();
    assert_eq!(
        decode_exact_with::<ConsensusMsg>(&bytes, &wire),
        Ok(request)
    );
    emit("msg_snapshot_request_v2", &bytes);
    // E6.5 (D-177): a committed range carrying a state certificate.
    let certified = ConsensusMsg::SyncResponse(SyncResponse {
        request_id: RequestId::new(5),
        blocks: vec![validated1.to_block()],
        tip_qc: None,
        certificates: vec![cert.cert().clone()],
    });
    let bytes = certified.to_canonical_bytes();
    assert_eq!(
        decode_exact_with::<ConsensusMsg>(&bytes, &wire),
        Ok(certified)
    );
    // Version 1 has no such field: the same bytes are trailing there.
    assert!(
        decode_exact_with::<ConsensusMsg>(
            &bytes,
            &sagittarius_types::Wire::new(1, ProtocolLimits::DEFAULT)
        )
        .is_err()
    );
    emit("msg_sync_response_certified", &bytes);
    // No certificates: the field is absent, and an explicit empty list is
    // not a second encoding.
    let plain = ConsensusMsg::SyncResponse(SyncResponse {
        request_id: RequestId::new(5),
        blocks: vec![validated1.to_block()],
        tip_qc: None,
        certificates: Vec::new(),
    });
    let mut bytes = plain.to_canonical_bytes();
    assert_eq!(decode_exact_with::<ConsensusMsg>(&bytes, &wire), Ok(plain));
    bytes.extend_from_slice(&0u32.to_be_bytes());
    assert!(decode_exact_with::<ConsensusMsg>(&bytes, &wire).is_err());

    // E6.3: block 1 through the toy executor (D-161 to D-164).
    let mut exec = sagittarius_config::AppExecutor::new(genesis, Blake3Hasher, Ed25519Verifier);
    let result = exec.apply_committed(&validated1).expect("block 1 executes");
    emit("exec_receipt_block1_tx", &result.receipts[0]);
    emit("exec_receipt_block1_set_change", &result.receipts[1]);
    assert_eq!(
        Receipt::from_bytes(&result.receipts[1]),
        Ok(Receipt::SetChange(
            sagittarius_execution::SetChangeOutcome::Pending
        ))
    );
    let mut current = vec![0x10];
    EpochNumber::ZERO.encode(&mut current);
    entries_v2.encode(&mut current);
    let mut pending = vec![0x11];
    EpochNumber::new(1).encode(&mut pending);
    entries_v2.encode(&mut pending);
    emit("system_current_element", &current);
    emit("system_pending_element", &pending);
    emit("exec_state_root_block1", result.state_root.as_bytes());
    emit(
        "exec_snapshot_block1",
        &exec.snapshot().expect("a snapshot after block 1").state,
    );
    out
}

#[test]
fn rust_matches_independent_python_v2_vectors() {
    let expected: Vec<(&str, &str)> = VECTORS_V2
        .lines()
        .filter(|line| !line.starts_with('#') && !line.is_empty())
        .map(|line| line.split_once(' ').expect("`name hex` line"))
        .collect();
    let actual = compute_v2();
    let expected_names: Vec<&str> = expected.iter().map(|(name, _)| *name).collect();
    let actual_names: Vec<&str> = actual.iter().map(|(name, _)| *name).collect();
    assert_eq!(actual_names, expected_names, "vector names and order");
    for ((name, want), (_, got)) in expected.iter().zip(&actual) {
        assert_eq!(&hex(got), want, "vector {name}");
    }
}

/// One encoding per value for the version 2 wire types: messages, the
/// genesis, set changes and epoch records.
#[test]
fn every_v2_golden_encoding_is_the_only_encoding_of_its_value() {
    use sagittarius_types::{EpochRecord, SetChange, decode_exact};
    let wire = Wire::with_epochs(2, ProtocolLimits::DEFAULT, 1_000);
    let limits = sagittarius_types::DecodeLimits::new(1 << 16, 1 << 16);
    let mut checked = 0;
    for line in VECTORS_V2
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
    {
        let (name, value) = line.split_once(' ').expect("`name hex` line");
        let bytes: Vec<u8> = (0..value.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&value[i..i + 2], 16).unwrap())
            .collect();
        let decode: Box<Reencode<'_>> = match name {
            n if n.starts_with("msg_") => Box::new(|b: &[u8]| {
                decode_exact_with::<ConsensusMsg>(b, &wire)
                    .ok()
                    .map(|m| m.to_canonical_bytes())
            }),
            "genesis_config" => {
                Box::new(|b: &[u8]| GenesisConfig::from_bytes(b).ok().map(|g| g.to_bytes()))
            }
            "set_change" => Box::new(|b: &[u8]| {
                decode_exact::<SetChange>(b, limits)
                    .ok()
                    .map(|c| c.to_canonical_bytes())
            }),
            "epoch_start_cert" => Box::new(|b: &[u8]| {
                decode_exact::<ParentCertificate>(b, limits)
                    .ok()
                    .map(|c| c.to_canonical_bytes())
            }),
            "epoch1_first_header" => Box::new(|b: &[u8]| {
                decode_exact_with::<sagittarius_types::BlockHeader>(b, &wire)
                    .ok()
                    .map(|h| h.to_canonical_bytes())
            }),
            "epoch1_first_id" => continue,
            "boundary_certificate_1000" => Box::new(|b: &[u8]| {
                decode_exact_with::<sagittarius_types::StateCertificate>(b, &wire)
                    .ok()
                    .map(|c| c.to_canonical_bytes())
            }),
            "epoch_link_0" => Box::new(|b: &[u8]| {
                decode_exact_with::<sagittarius_types::EpochLink>(b, &wire)
                    .ok()
                    .map(|l| l.to_canonical_bytes())
            }),
            n if n.starts_with("epoch") => Box::new(|b: &[u8]| {
                decode_exact::<EpochRecord>(b, limits)
                    .ok()
                    .map(|r| r.to_canonical_bytes())
            }),
            n if n.starts_with("exec_receipt_") => {
                Box::new(|b: &[u8]| Receipt::from_bytes(b).ok().map(Receipt::to_bytes))
            }
            _ => continue,
        };
        assert_one_encoding(name, &bytes, decode);
        checked += 1;
    }
    // A proposal, two state votes, genesis, a set change, two epoch records,
    // two receipts, and since E6.4 an epoch start certificate, epoch 1's
    // first header and a `NewView` carrying the certificate, a boundary
    // certificate, an epoch link and a version 2 snapshot request, and
    // since E6.5 a gossiped set change and a committed range carrying a
    // state certificate.
    assert_eq!(checked, 17);
}
