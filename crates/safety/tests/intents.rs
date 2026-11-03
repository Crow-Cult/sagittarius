//! The persist → sign → release handshake (E2.2.3): duplicate, stale, and
//! unexpected completions never authorize anything, and journal trouble stops
//! signing.

mod common;

use common::{Blocks, Node, r};
use sagittarius_crypto::Ed25519Verifier;
use sagittarius_safety::{Authorization, CompletionError, MAX_PENDING, Refusal};
use sagittarius_testkit::TestNetwork;
use sagittarius_types::{Domain, IntentId, JournalSequence, SafetyJournal, TimeoutStatement};

fn net() -> TestNetwork {
    TestNetwork::new(&[1, 1, 1, 1])
}

#[test]
fn a_signature_is_released_only_after_the_matching_acknowledgment() {
    let net = net();
    let blocks = Blocks::new(&net, 1);
    let mut node = Node::new(&net, 0);
    let intent = node.rules.authorize_vote(blocks.at(1), r(1)).unwrap();
    let id = intent.id();

    // A correct signature over the statement, before the record is durable.
    let premature = net.signer(0).sign(
        Domain::VoteSignature,
        &intent.authorization().statement_bytes().unwrap(),
    );
    assert_eq!(
        node.rules.signed(id, premature, &Ed25519Verifier),
        Err(CompletionError::NotPersisted(id))
    );
    let stranger = IntentId::new(id.get() + 100);
    assert_eq!(
        node.rules.persisted(stranger, JournalSequence::new(1)),
        Err(CompletionError::Unknown(stranger))
    );
    assert_eq!(node.rules.durable().last_voted_view(), r(0));

    let durable = node.persist(&intent).unwrap().unwrap();
    assert_eq!(durable.id(), id);
    assert_eq!(
        node.rules.persisted(id, JournalSequence::new(99)),
        Err(CompletionError::AlreadyPersisted(id))
    );
    assert_eq!(node.rules.durable().last_voted_view(), r(1));

    let signature = node.sign(&durable);
    assert_eq!(signature, premature, "same durable bytes as reserved");
    let signed = node.deliver(id, signature).unwrap();
    assert_eq!(signed.signature(), &signature);
    assert_eq!(
        node.deliver(id, signature),
        Err(CompletionError::Unknown(id)),
        "duplicate signature completion"
    );
    assert_eq!(node.rules.pending(), 0);
}

#[test]
fn signatures_that_do_not_match_the_durable_statement_are_rejected() {
    let net = net();
    let blocks = Blocks::new(&net, 1);
    let mut node = Node::new(&net, 0);
    let intent = node.rules.authorize_vote(blocks.at(1), r(1)).unwrap();
    let durable = node.persist(&intent).unwrap().unwrap();
    let id = durable.id();

    let other_key = durable.sign_with(net.signer(1));
    assert_eq!(
        node.deliver(id, other_key),
        Err(CompletionError::BadSignature(id))
    );
    let other_domain = net
        .signer(0)
        .sign(Domain::ProposalSignature, durable.statement_bytes());
    assert_eq!(
        node.deliver(id, other_domain),
        Err(CompletionError::BadSignature(id))
    );
    let other_statement = net.signer(0).sign(
        Domain::TimeoutSignature,
        &sagittarius_types::Encode::to_canonical_bytes(&TimeoutStatement {
            context: *net.context(),
            epoch: sagittarius_types::EpochNumber::ZERO,
            view: r(1),
        }),
    );
    assert_eq!(
        node.deliver(id, other_statement),
        Err(CompletionError::BadSignature(id))
    );
    // The intent is still durable and can be signed correctly.
    let signature = node.sign(&durable);
    assert!(node.deliver(id, signature).is_ok());
}

#[test]
fn reservation_blocks_conflicts_but_lets_other_intents_stack() {
    let net = net();
    let blocks = Blocks::new(&net, 2);
    let leader = net.leader_index(r(2));
    let mut node = Node::new(&net, leader);
    node.vote(blocks.at(1)).unwrap();

    let proposal = node.rules.authorize_proposal(blocks.at(2)).unwrap();
    let vote = node.rules.authorize_vote(blocks.at(2), r(2)).unwrap();
    let timeout = node.rules.authorize_timeout(r(2)).unwrap();
    assert_eq!(node.rules.pending(), 3);
    assert!(matches!(
        node.rules.authorize_vote(&blocks.child(1, 2, 7), r(2)),
        Err(Refusal::AlreadyVoted { .. })
    ));
    assert!(matches!(
        node.rules.authorize_proposal(&blocks.child(1, 2, 7)),
        Err(Refusal::AlreadyProposed { .. })
    ));
    // Durable state trails the reservation until each record is acknowledged.
    assert_eq!(node.rules.durable().last_voted_view(), r(1));
    assert_eq!(node.rules.reserved().last_voted_view(), r(2));

    let signed: Vec<_> = [proposal, vote, timeout]
        .iter()
        .map(|i| node.complete(i))
        .collect();
    assert!(signed[0].proposal().is_some());
    assert!(signed[1].vote().is_some());
    assert!(signed[2].timeout().is_some());
    assert_eq!(node.rules.durable(), node.rules.reserved());
    node.assert_no_conflicting_signatures();
}

#[test]
fn an_out_of_order_acknowledgment_stops_signing() {
    let net = net();
    let mut node = Node::new(&net, 0);
    let first = node.rules.authorize_timeout(r(1)).unwrap();
    let second = node.rules.authorize_timeout(r(2)).unwrap();
    let sequence = node.journal.append(second.record().to_bytes()).unwrap();
    assert_eq!(
        node.rules.persisted(second.id(), sequence),
        Err(CompletionError::OutOfOrder {
            expected: first.id(),
            found: second.id()
        })
    );
    assert!(node.rules.is_failed());
    assert_eq!(node.rules.authorize_timeout(r(3)), Err(Refusal::Failed));
    assert_eq!(
        node.rules.persisted(first.id(), JournalSequence::new(50)),
        Err(CompletionError::Failed)
    );
}

#[test]
fn a_journal_sequence_that_does_not_increase_stops_signing() {
    let net = net();
    let mut node = Node::new(&net, 0);
    let first = node.rules.authorize_timeout(r(1)).unwrap();
    node.rules
        .persisted(first.id(), JournalSequence::new(5))
        .unwrap();
    let second = node.rules.authorize_timeout(r(2)).unwrap();
    assert_eq!(
        node.rules.persisted(second.id(), JournalSequence::new(5)),
        Err(CompletionError::SequenceNotIncreasing {
            last: JournalSequence::new(5),
            found: JournalSequence::new(5)
        })
    );
    assert!(node.rules.is_failed());
}

#[test]
fn a_journal_failure_stops_all_signing_until_restart() {
    let net = net();
    let blocks = Blocks::new(&net, 2);
    let mut node = Node::new(&net, 0);
    let vote = node.rules.authorize_vote(blocks.at(1), r(1)).unwrap();
    let durable = node.persist(&vote).unwrap().unwrap();
    let timeout = node.rules.authorize_timeout(r(1)).unwrap();
    assert_eq!(
        node.persist_with(
            &timeout,
            sagittarius_testkit::mocks::JournalFault::BeforeWrite
        ),
        Ok(None)
    );
    assert!(node.rules.is_failed());
    // Even the vote that was already durable is no longer released.
    let signature = durable.sign_with(net.signer(0));
    assert_eq!(
        node.deliver(durable.id(), signature),
        Err(CompletionError::Failed)
    );
    assert_eq!(
        node.rules.authorize_vote(blocks.at(2), r(2)),
        Err(Refusal::Failed)
    );
    // Restart: the vote's record is durable, so it resumes; signing works again.
    let resume = node.crash().expect("durable vote resumes");
    assert_eq!(resume.authorization(), durable.authorization());
    assert!(!node.rules.is_failed());
    node.vote(blocks.at(2)).unwrap();
}

#[test]
fn in_flight_intents_are_bounded() {
    let net = net();
    let blocks = Blocks::new(&net, 3);
    let mut node = Node::new(&net, 0);
    let intents: Vec<_> = (1..=MAX_PENDING as u64)
        .map(|v| node.rules.authorize_timeout(r(v)).unwrap())
        .collect();
    assert_eq!(node.rules.authorize_timeout(r(99)), Err(Refusal::Busy));
    assert_eq!(
        node.rules.authorize_vote(blocks.at(3), r(3)),
        Err(Refusal::Busy)
    );
    // A halt is never refused for lack of room.
    let evidence = sagittarius_safety::HaltEvidence::conflicting_commit(
        blocks.at(1).height(),
        blocks.at(1).id(),
        blocks.child(0, 2, 1).id(),
    )
    .unwrap();
    let halt = node.rules.halt(evidence).unwrap();
    for intent in &intents {
        assert_eq!(node.persist(intent), Ok(None), "halted: nothing to sign");
    }
    assert_eq!(node.persist(&halt), Ok(None));
    assert_eq!(node.rules.pending(), 0);
}

#[test]
fn halt_withholds_signatures_already_in_flight() {
    let net = net();
    let blocks = Blocks::new(&net, 2);
    let mut node = Node::new(&net, 0);
    let vote = node.rules.authorize_vote(blocks.at(1), r(1)).unwrap();
    let durable = node.persist(&vote).unwrap().unwrap();
    let signature = node.sign(&durable);

    let evidence = sagittarius_safety::HaltEvidence::conflicting_commit(
        blocks.at(1).height(),
        blocks.at(1).id(),
        blocks.child(0, 2, 1).id(),
    )
    .unwrap();
    let halt = node.rules.halt(evidence.clone()).unwrap();
    assert_eq!(
        node.deliver(durable.id(), signature),
        Err(CompletionError::Halted)
    );
    assert!(matches!(node.rules.halt(evidence), Err(Refusal::Halted)));
    node.persist(&halt).unwrap();
    assert!(node.rules.durable().halt().is_some());
    assert!(node.sent.is_empty());
    assert!(matches!(
        node.signed_ever.as_slice(),
        [(Authorization::Vote(_), _)]
    ));
}
