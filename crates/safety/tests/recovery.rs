//! Recovery and halting (E2.2.4) and the crash model (E2.2.5): a crash at
//! every signing boundary, then a restart, never yields conflicting signatures.

mod common;

use common::{BOUNDARIES, Blocks, Boundary, Node, config, decoded, r};
use sagittarius_safety::{
    Authorization, HaltEvidence, RECORD_VERSION, Recovered, RecoveryError, Refusal, SafetyRecord,
    SafetyRules,
};
use sagittarius_testkit::TestNetwork;
use sagittarius_types::{
    CertError, DecodeError, EpochNumber, JournalSequence, ParentCertificate, ProposalStatement,
    TimeoutStatement, VoteStatement,
};

fn net() -> TestNetwork {
    TestNetwork::new(&[1, 1, 1, 1])
}

#[test]
fn every_boundary_of_a_vote_survives_a_crash_without_conflict() {
    let net = net();
    let blocks = Blocks::new(&net, 3);
    let sibling = blocks.child(2, 3, 0xee);
    for boundary in BOUNDARIES {
        let mut node = Node::new(&net, 0);
        node.vote(blocks.at(1)).unwrap();
        node.vote(blocks.at(2)).unwrap();

        let intent = node.rules.authorize_vote(blocks.at(3), r(3)).unwrap();
        let before_crash = node.run_to(&intent, boundary);
        let resume = node.crash();

        let durable = !matches!(boundary, Boundary::BeforePersist | Boundary::WriteLost);
        assert_eq!(
            node.rules.durable().last_voted_view(),
            r(if durable { 3 } else { 2 }),
            "{boundary:?}"
        );
        let sibling_vote = node.rules.authorize_vote(&sibling, r(3));
        if durable {
            // The recovered intent is exactly the original vote.
            let resume = resume.expect("durable vote resumes");
            assert_eq!(
                resume.authorization(),
                intent.authorization(),
                "{boundary:?}"
            );
            assert!(
                matches!(sibling_vote, Err(Refusal::AlreadyVoted { .. })),
                "{boundary:?}: {sibling_vote:?}"
            );
            let signature = node.sign(&resume);
            if let Some(original) = before_crash {
                assert_eq!(
                    signature, original,
                    "{boundary:?}: same bytes, same signature"
                );
            }
            node.deliver(resume.id(), signature).unwrap();
        } else {
            // Nothing was durable, so nothing was signed; a different vote in
            // the view is now allowed and cannot conflict with anything.
            assert!(before_crash.is_none());
            assert_eq!(
                resume.map(|d| *d.authorization()),
                node.signed_ever.last().map(|(a, _)| *a),
                "{boundary:?}: resume is the previous durable vote"
            );
            let sibling_vote = sibling_vote.unwrap();
            node.complete(&sibling_vote);
        }
        node.assert_no_conflicting_signatures();
    }
}

#[test]
fn every_boundary_of_a_proposal_survives_a_crash_without_equivocation() {
    let net = net();
    let blocks = Blocks::new(&net, 2);
    let leader = net.leader_index(r(3));
    let proposal = blocks.child(2, 3, 1);
    let equivocation = blocks.child(2, 3, 2);
    for boundary in BOUNDARIES {
        let mut node = Node::new(&net, leader);
        let intent = node.rules.authorize_proposal(&proposal).unwrap();
        node.run_to(&intent, boundary);
        let resume = node.crash();
        let other = node.rules.authorize_proposal(&equivocation);
        if matches!(boundary, Boundary::BeforePersist | Boundary::WriteLost) {
            assert!(resume.is_none());
            node.complete(&other.unwrap());
        } else {
            assert!(
                matches!(other, Err(Refusal::AlreadyProposed { .. })),
                "{boundary:?}"
            );
            let resume = resume.unwrap();
            let signature = node.sign(&resume);
            node.deliver(resume.id(), signature).unwrap();
        }
        node.assert_no_conflicting_signatures();
    }
}

#[test]
fn a_crash_between_stacked_intents_keeps_every_durable_update() {
    let net = net();
    let blocks = Blocks::new(&net, 3);
    let mut node = Node::new(&net, 0);
    node.vote(blocks.at(1)).unwrap();
    let vote = node.rules.authorize_vote(blocks.at(2), r(2)).unwrap();
    let timeout = node.rules.authorize_timeout(r(2)).unwrap();
    node.persist(&vote).unwrap();
    node.persist(&timeout).unwrap();
    let resume = node.crash().unwrap();
    // The last record is the timeout; its snapshot still holds the vote's lock.
    assert!(matches!(resume.authorization(), Authorization::Timeout(_)));
    assert_eq!(node.rules.durable().last_voted_view(), r(2));
    assert_eq!(node.rules.durable().locked_qc().view(), r(1));
    assert!(matches!(
        node.rules.authorize_vote(&blocks.child(1, 2, 3), r(2)),
        Err(Refusal::AlreadyVoted { .. })
    ));
}

#[test]
fn halt_and_its_evidence_survive_restart() {
    let net = net();
    let blocks = Blocks::new(&net, 2);
    let certs = net.cert_verifier();
    // The leader of round 3, so the halt must also stop its proposal.
    let leader = net.leader_index(r(3));
    let proposal = blocks.child(2, 3, 1);
    assert!(
        Node::new(&net, leader)
            .rules
            .authorize_proposal(&proposal)
            .is_ok(),
        "near miss: without a halt the leader may propose"
    );
    let mut node = Node::new(&net, leader);
    node.vote(blocks.at(1)).unwrap();
    let x = blocks.child(1, 2, 1);
    let y = blocks.child(1, 2, 2);
    let evidence = HaltEvidence::conflicting_qcs(
        &certs.verify_qc(&net.full_qc(x.round(), x.id())).unwrap(),
        &certs.verify_qc(&net.full_qc(y.round(), y.id())).unwrap(),
    )
    .unwrap();
    let halt = node.rules.halt(evidence.clone()).unwrap();
    node.persist(&halt).unwrap();
    assert_eq!(
        node.rules.authorize_proposal(&proposal),
        Err(Refusal::Halted)
    );

    for _ in 0..2 {
        let resume = node.crash();
        assert!(resume.is_none(), "nothing is signed again after a halt");
        assert_eq!(node.rules.durable().halt(), Some(&evidence));
        assert_eq!(
            node.rules.authorize_vote(blocks.at(2), r(2)),
            Err(Refusal::Halted)
        );
        assert_eq!(node.rules.authorize_timeout(r(2)), Err(Refusal::Halted));
        assert_eq!(
            node.rules.authorize_proposal(&proposal),
            Err(Refusal::Halted)
        );
    }
}

#[test]
fn a_halt_that_never_became_durable_is_not_recovered() {
    let net = net();
    let blocks = Blocks::new(&net, 2);
    let mut node = Node::new(&net, 0);
    node.vote(blocks.at(1)).unwrap();
    let evidence = HaltEvidence::conflicting_commit(
        blocks.at(1).height(),
        blocks.at(1).id(),
        blocks.child(0, 2, 1).id(),
    )
    .unwrap();
    let halt = node.rules.halt(evidence).unwrap();
    node.run_to(&halt, Boundary::WriteLost);
    node.crash();
    assert!(node.rules.durable().halt().is_none());
    // Consensus must detect the conflict again and halt; until then, the
    // safety rules alone still prevent conflicting votes.
}

#[test]
fn empty_journal_recovers_the_genesis_state() {
    let net = net();
    let Recovered { rules, resume } =
        SafetyRules::recover(config(&net, 0), &net.cert_verifier(), &[]).unwrap();
    assert!(resume.is_none());
    assert_eq!(rules.durable().last_voted_view(), r(0));
    assert_eq!(rules.durable().last_proposed_view(), r(0));
    assert_eq!(
        rules.durable().locked_qc().block_id(),
        net.genesis().genesis_id()
    );
}

fn vote_statement(
    net: &TestNetwork,
    view: u64,
    block: sagittarius_types::BlockId,
) -> VoteStatement {
    VoteStatement {
        context: *net.context(),
        epoch: EpochNumber::ZERO,
        view: r(view),
        block_id: block,
    }
}

#[test]
fn records_round_trip_through_their_encoding() {
    let net = net();
    let blocks = Blocks::new(&net, 2);
    let qc = net.full_qc(r(1), blocks.at(1).id());
    let certs = net.cert_verifier();
    let other = blocks.child(0, 1, 9);
    let evidence = [
        HaltEvidence::conflicting_qcs(
            &certs.verify_qc(&qc).unwrap(),
            &certs.verify_qc(&net.full_qc(r(1), other.id())).unwrap(),
        )
        .unwrap(),
        HaltEvidence::conflicting_commit(blocks.at(1).height(), blocks.at(1).id(), other.id())
            .unwrap(),
    ];
    let authorizations = [
        Authorization::Nothing,
        Authorization::Vote(vote_statement(&net, 2, blocks.at(2).id())),
        Authorization::Timeout(TimeoutStatement {
            context: *net.context(),
            epoch: EpochNumber::ZERO,
            view: r(2),
        }),
        Authorization::Proposal(ProposalStatement {
            context: *net.context(),
            epoch: EpochNumber::ZERO,
            round: r(2),
            block_id: blocks.at(2).id(),
        }),
    ];
    for authorization in authorizations {
        for halt in [None, Some(evidence[0].clone()), Some(evidence[1].clone())] {
            for locked_qc in [
                ParentCertificate::Genesis,
                ParentCertificate::Quorum(qc.clone()),
            ] {
                let record = SafetyRecord {
                    epoch: EpochNumber::new(3),
                    last_voted_view: r(2),
                    last_proposed_view: r(2),
                    locked_qc,
                    halt: halt.clone(),
                    authorization,
                };
                let bytes = record.to_bytes();
                assert_eq!(bytes[0], RECORD_VERSION);
                assert_eq!(SafetyRecord::from_bytes(&bytes), Ok(record));
                let mut trailing = bytes.clone();
                trailing.push(0);
                assert!(matches!(
                    SafetyRecord::from_bytes(&trailing),
                    Err(DecodeError::TrailingBytes { .. })
                ));
                let mut future = bytes.clone();
                future[0] = RECORD_VERSION + 1;
                assert!(SafetyRecord::from_bytes(&future).is_err());
                for cut in 0..bytes.len() {
                    assert!(SafetyRecord::from_bytes(&bytes[..cut]).is_err());
                }
            }
        }
    }
}

/// A journal of three good records, then each kind of corruption.
#[test]
fn recovery_rejects_journals_that_lost_or_rewrote_acknowledged_records() {
    let net = net();
    let blocks = Blocks::new(&net, 3);
    let mut node = Node::new(&net, 0);
    for v in 1..=3 {
        node.vote(blocks.at(v)).unwrap();
    }
    let good = decoded(&node.journal);
    let certs = net.cert_verifier();
    let recover = |records: &[(JournalSequence, SafetyRecord)]| {
        SafetyRules::recover(config(&net, 0), &certs, records)
    };
    assert!(recover(&good).is_ok());

    // A record went missing from the middle or the end: still a valid prefix.
    assert!(recover(&good[..2]).is_ok());

    let mut reordered = good.clone();
    reordered.swap(1, 2);
    assert!(matches!(
        recover(&reordered),
        Err(RecoveryError::SequenceNotIncreasing { .. })
    ));

    // Same sequences, but the last record's state went backwards.
    let mut rolled_back = good.clone();
    rolled_back[2].1 = good[0].1.clone();
    assert_eq!(
        recover(&rolled_back).map(|_| ()),
        Err(RecoveryError::Regression(good[2].0))
    );

    let mut foreign = good.clone();
    let other = TestNetwork::new(&[1, 1, 1, 2]);
    foreign[2].1.authorization = Authorization::Vote(vote_statement(&other, 3, blocks.at(3).id()));
    assert_eq!(
        recover(&foreign).map(|_| ()),
        Err(RecoveryError::ForeignStatement(good[2].0))
    );

    // A vote beyond the record's own last_voted_view.
    let mut inconsistent = good.clone();
    inconsistent[2].1.authorization =
        Authorization::Vote(vote_statement(&net, 9, blocks.at(3).id()));
    assert_eq!(
        recover(&inconsistent).map(|_| ()),
        Err(RecoveryError::Inconsistent(good[2].0))
    );

    // A lock whose signatures were tampered with.
    let mut tampered = good.clone();
    if let ParentCertificate::Quorum(qc) = &mut tampered[2].1.locked_qc {
        qc.view = r(1);
    }
    assert!(matches!(
        recover(&tampered),
        Err(RecoveryError::Certificate(
            _,
            CertError::BadSignature { .. }
        ))
    ));

    let other_certs = other.cert_verifier();
    assert_eq!(
        SafetyRules::recover(config(&net, 0), &other_certs, &good).map(|_| ()),
        Err(RecoveryError::VerifierMismatch)
    );
}
