//! V2, P2, and O1 authorization rules, with multi-view traces taken from the
//! protocol rather than from the code's own predicate (verification strategy).

mod common;

use common::{Blocks, Node, r};
use sagittarius_safety::{Authorization, HaltEvidence, Refusal};
use sagittarius_testkit::TestNetwork;
use sagittarius_types::{ParentCertificate, Round, VerifiedParent};

fn net() -> TestNetwork {
    TestNetwork::new(&[1, 1, 1, 1])
}

#[test]
fn votes_follow_the_chain_and_lock_on_each_justify() {
    let net = net();
    let blocks = Blocks::new(&net, 5);
    let mut node = Node::new(&net, 0);
    assert_eq!(node.rules.durable().locked_qc().view(), r(0));
    for v in 1..=5 {
        let signed = node.vote(blocks.at(v)).unwrap();
        let vote = signed.vote().unwrap();
        assert_eq!((vote.view, vote.block_id), (r(v), blocks.at(v).id()));
        net.cert_verifier().verify_vote(&vote).unwrap();
        let state = node.rules.durable();
        assert_eq!(state.last_voted_view(), r(v));
        assert_eq!(
            state.locked_qc().view(),
            r(v - 1),
            "lock moves to the justify"
        );
    }
}

#[test]
fn one_vote_per_view_even_before_the_first_is_durable() {
    let net = net();
    let blocks = Blocks::new(&net, 2);
    let mut node = Node::new(&net, 0);
    node.vote(blocks.at(1)).unwrap();
    let sibling = blocks.child(1, 2, 0xaa);
    let first = node.rules.authorize_vote(blocks.at(2), r(2)).unwrap();
    // The first intent is only reserved, not persisted, and still blocks.
    assert_eq!(
        node.rules.authorize_vote(&sibling, r(2)),
        Err(Refusal::AlreadyVoted {
            view: r(2),
            last_voted: r(2)
        })
    );
    node.complete(&first);
    assert!(matches!(
        node.rules.authorize_vote(&sibling, r(2)),
        Err(Refusal::AlreadyVoted { .. })
    ));
    // Not even the same block twice: one signature per view.
    assert!(matches!(
        node.rules.authorize_vote(blocks.at(2), r(2)),
        Err(Refusal::AlreadyVoted { .. })
    ));
}

#[test]
fn votes_only_in_the_current_view() {
    let net = net();
    let blocks = Blocks::new(&net, 3);
    let mut node = Node::new(&net, 0);
    assert_eq!(
        node.rules.authorize_vote(blocks.at(3), r(4)),
        Err(Refusal::NotCurrentView {
            view: r(3),
            current: r(4)
        })
    );
    assert_eq!(node.rules.pending(), 0, "a refusal reserves nothing");
}

/// The TLC counterexample for `nolock.cfg`, replayed against the vote rule:
/// block 1 is certified in view 1 and block 2 (justified by `QC_1`) in view 2, so
/// block 1 commits. A conflicting block justified by genesis must not get the
/// vote of anyone who voted for block 2.
#[test]
fn lock_refuses_the_no_lock_counterexample() {
    let net = net();
    let blocks = Blocks::new(&net, 2);
    let mut node = Node::new(&net, 0);
    node.vote(blocks.at(1)).unwrap();
    node.vote(blocks.at(2)).unwrap();
    assert_eq!(node.rules.durable().locked_qc().view(), r(1));

    let conflicting = blocks.child(0, 4, 0xbb);
    assert_eq!(
        node.rules.authorize_vote(&conflicting, r(4)),
        Err(Refusal::BelowLock {
            justify: r(0),
            locked: r(1)
        })
    );
    // Near miss: a block justified by the locked certificate itself (equal
    // rank) is accepted, and the lock does not move.
    let same_rank = blocks.child(1, 4, 0xcc);
    node.vote(&same_rank).unwrap();
    assert_eq!(node.rules.durable().locked_qc().view(), r(1));
    assert_eq!(
        node.rules.durable().locked_qc().block_id(),
        blocks.at(1).id()
    );
}

#[test]
fn lock_rises_with_higher_justify_and_never_falls() {
    let net = net();
    let blocks = Blocks::new(&net, 6);
    let mut node = Node::new(&net, 0);
    node.vote(&blocks.child(3, 5, 1)).unwrap();
    assert_eq!(node.rules.durable().locked_qc().view(), r(3));
    // Justified one view below the lock: refused at the boundary.
    assert_eq!(
        node.rules.authorize_vote(&blocks.child(2, 6, 2), r(6)),
        Err(Refusal::BelowLock {
            justify: r(2),
            locked: r(3)
        })
    );
    node.vote(&blocks.child(3, 7, 3)).unwrap();
    assert_eq!(node.rules.durable().locked_qc().view(), r(3));
    node.vote(&blocks.child(6, 8, 4)).unwrap();
    assert_eq!(node.rules.durable().locked_qc().view(), r(6));
    for (justify, view) in [(5, 9), (4, 10), (0, 11)] {
        assert!(matches!(
            node.rules
                .authorize_vote(&blocks.child(justify, view, 5), r(view)),
            Err(Refusal::BelowLock { .. })
        ));
    }
}

/// HotStuff-2 needs no ancestry check (verification review, 2026-11-10): a
/// node locked on `QC_3` of the main chain votes for a block on another fork
/// whose justify, `QC_5` of a fork block off B2, is higher, and its lock moves
/// to that fork. Near misses: a block on that fork justified below the new
/// lock is refused, and the lock never returns to the main chain's `QC_3`.
#[test]
fn a_higher_certificate_on_another_fork_is_voted_and_moves_the_lock() {
    let net = net();
    let blocks = Blocks::new(&net, 4);
    let mut node = Node::new(&net, 0);
    for v in 1..=4 {
        node.vote(blocks.at(v)).unwrap();
    }
    let locked = node.rules.durable().locked_qc().clone();
    assert_eq!(
        (locked.view(), locked.block_id()),
        (r(3), blocks.at(3).id())
    );

    // F5 forks off B2, so B3 (the lock) is not an ancestor of anything on it.
    let f5 = blocks.child(2, 5, 0xf5);
    let qc_f5 = ParentCertificate::Quorum(net.full_qc(f5.round(), f5.id()));
    let on_fork = blocks.child_of(&f5.as_parent(), qc_f5.clone(), 6, 1);
    let signed = node.vote(&on_fork).unwrap();
    assert_eq!(signed.vote().unwrap().block_id, on_fork.id());
    let lock = node.rules.durable().locked_qc();
    assert_eq!((lock.view(), lock.block_id()), (r(5), f5.id()));

    // The main chain's QC_4 is now below the lock.
    assert_eq!(
        node.rules.authorize_vote(&blocks.child(4, 7, 2), r(7)),
        Err(Refusal::BelowLock {
            justify: r(4),
            locked: r(5)
        })
    );
    // A fork block justified by QC_2 (its own base) is refused too.
    assert!(matches!(
        node.rules.authorize_vote(&blocks.child(2, 8, 3), r(8)),
        Err(Refusal::BelowLock { .. })
    ));
    // The fork's own certificate still admits votes; the lock stays.
    node.vote(&blocks.child_of(&f5.as_parent(), qc_f5, 9, 4))
        .unwrap();
    assert_eq!(node.rules.durable().locked_qc().block_id(), f5.id());
}

#[test]
fn a_certificate_conflicting_with_the_lock_yields_halt_evidence() {
    let net = net();
    let blocks = Blocks::new(&net, 2);
    let certs = net.cert_verifier();
    let mut node = Node::new(&net, 0);
    // Two blocks certified in view 3: possible only beyond the fault bound.
    let x = blocks.child(2, 3, 1);
    let y = blocks.child(2, 3, 2);
    let qc = |b: &sagittarius_types::ValidatedBlock| net.full_qc(b.round(), b.id());
    node.vote(&blocks.child_of(&x.as_parent(), ParentCertificate::Quorum(qc(&x)), 4, 0))
        .unwrap();
    assert_eq!(node.rules.durable().locked_qc().block_id(), x.id());

    let on_y = blocks.child_of(&y.as_parent(), ParentCertificate::Quorum(qc(&y)), 5, 0);
    let Err(Refusal::ConflictingCertificates(evidence)) = node.rules.authorize_vote(&on_y, r(5))
    else {
        panic!("expected conflicting-certificate evidence");
    };
    let (a, b) = evidence.qcs().unwrap();
    assert_eq!((a.view, b.view), (r(3), r(3)));
    let expected = HaltEvidence::conflicting_qcs(
        &certs.verify_qc(&qc(&x)).unwrap(),
        &certs.verify_qc(&qc(&y)).unwrap(),
    );
    assert_eq!(Some((*evidence).clone()), expected);

    let halt = node.rules.halt(*evidence).unwrap();
    assert_eq!(*halt.authorization(), Authorization::Nothing);
    assert_eq!(node.persist(&halt), Ok(None));
    assert!(node.rules.durable().halt().is_some());
    assert_eq!(node.rules.authorize_vote(&on_y, r(5)), Err(Refusal::Halted));
    assert_eq!(node.rules.authorize_timeout(r(5)), Err(Refusal::Halted));
}

#[test]
fn evidence_requires_a_real_conflict() {
    let net = net();
    let blocks = Blocks::new(&net, 3);
    let certs = net.cert_verifier();
    let b = blocks.at(2);
    let full = certs.verify_qc(&net.full_qc(b.round(), b.id())).unwrap();
    let partial = certs
        .verify_qc(&net.qc(b.round(), b.id(), [0, 1, 2]))
        .unwrap();
    assert_eq!(
        HaltEvidence::conflicting_qcs(&full, &partial),
        None,
        "same block"
    );
    let other = blocks.at(3);
    let next_view = certs
        .verify_qc(&net.full_qc(other.round(), other.id()))
        .unwrap();
    assert_eq!(
        HaltEvidence::conflicting_qcs(&full, &next_view),
        None,
        "different views"
    );
    let id = b.id();
    assert_eq!(HaltEvidence::conflicting_commit(b.height(), id, id), None);
}

#[test]
fn certificates_from_another_chain_are_refused() {
    let net = net();
    let foreign_net = TestNetwork::new(&[1, 1, 1, 2]);
    let foreign = Blocks::new(&foreign_net, 2);
    let mut node = Node::new(&net, 0);
    assert_eq!(
        node.rules.authorize_vote(foreign.at(2), r(2)),
        Err(Refusal::WrongContext)
    );
    // Genesis of another chain has another genesis ID at the same view 0.
    assert_eq!(
        node.rules.authorize_vote(foreign.at(1), r(1)),
        Err(Refusal::WrongContext)
    );
    assert!(matches!(
        node.rules.durable().locked_qc(),
        VerifiedParent::Genesis { .. }
    ));
}

#[test]
fn timeout_raises_last_voted_view_and_blocks_a_vote_in_that_view() {
    let net = net();
    let blocks = Blocks::new(&net, 4);
    let mut node = Node::new(&net, 0);
    let signed = node.timeout(2).unwrap();
    net.cert_verifier()
        .verify_timeout(&signed.timeout().unwrap())
        .unwrap();
    assert_eq!(node.rules.durable().last_voted_view(), r(2));
    assert!(matches!(
        node.rules.authorize_vote(blocks.at(2), r(2)),
        Err(Refusal::AlreadyVoted { .. })
    ));
    // A timeout for an older view never lowers it.
    node.timeout(1).unwrap();
    assert_eq!(node.rules.durable().last_voted_view(), r(2));
    node.vote(blocks.at(3)).unwrap();
    // Voting and then timing out in the same view is allowed (O1).
    node.timeout(3).unwrap();
    assert_eq!(node.rules.durable().last_voted_view(), r(3));
    assert_eq!(
        node.rules.authorize_timeout(Round::ZERO),
        Err(Refusal::ZeroView)
    );
}

#[test]
fn one_proposal_per_round_and_only_by_its_proposer() {
    let net = net();
    let blocks = Blocks::new(&net, 3);
    let leader = net.leader_index(r(4));
    let other = (leader + 1) % net.len();
    let proposal = blocks.child(3, 4, 1);
    let equivocation = blocks.child(3, 4, 2);

    let mut not_leader = Node::new(&net, other);
    assert_eq!(
        not_leader.rules.authorize_proposal(&proposal),
        Err(Refusal::NotProposer)
    );

    let mut node = Node::new(&net, leader);
    let intent = node.rules.authorize_proposal(&proposal).unwrap();
    assert_eq!(
        node.rules.authorize_proposal(&equivocation),
        Err(Refusal::AlreadyProposed {
            round: r(4),
            last_proposed: r(4)
        })
    );
    let signed = node.complete(&intent);
    let (statement, signature) = signed.proposal().unwrap();
    assert_eq!(statement.block_id, proposal.id());
    let message = net.proposal(proposal.to_block(), None);
    assert_eq!(message.signature, signature);
    assert_eq!(node.rules.durable().last_proposed_view(), r(4));
    assert!(matches!(
        node.rules.authorize_proposal(&blocks.child(2, 3, 9)),
        Err(Refusal::NotProposer | Refusal::AlreadyProposed { .. })
    ));
    // Proposing does not count as voting; the leader still votes for its block.
    node.vote(&proposal).unwrap();
}
