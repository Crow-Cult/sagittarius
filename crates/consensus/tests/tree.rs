//! E2.3 block tree: insertion, ancestry, conflicts with the committed tip,
//! orphans and bounded fetches, the QC index and `high_qc`, and pruning.

mod common;

use common::{Fx, ids, r};
use sagittarius_consensus::{FixedLeader, PathError, Rejection, TreeLimits};
use sagittarius_testkit::TestNetwork;
use sagittarius_types::{
    CertError, CertificateProof, Height, ParentCertificate, Payload, ProposalError, VerifiedParent,
    VerifiedQc,
};

fn net() -> TestNetwork {
    TestNetwork::new(&[1, 1, 1, 1])
}

fn small(max_orphans: usize, max_fetches: usize) -> TreeLimits {
    TreeLimits {
        max_orphans,
        max_orphan_bytes: 1 << 20,
        max_fetches,
        max_unrequested_per_round: 1,
    }
}

#[test]
fn proposals_on_known_parents_are_validated_stored_and_reported() {
    let net = net();
    let fx = Fx::new(&net, 5);
    let mut tree = fx.tree();
    for v in 1..=5 {
        let events = fx.propose(&mut tree, fx.at(v));
        assert_eq!(events.inserted, vec![fx.at(v).id()]);
        assert_eq!(events.proposals.len(), 1);
        assert_eq!(events.proposals[0].block(), fx.at(v));
        assert_eq!(
            events.high_qc_raised,
            v > 1,
            "justify of block {v} is QC_{}",
            v - 1
        );
        assert!(events.fetches.is_empty() && events.rejected.is_empty());
    }
    assert_eq!(tree.len(), 5);
    assert_eq!(tree.high_qc().view(), r(4));
    assert_eq!(
        tree.certificate(&fx.at(4).id()).map(VerifiedQc::view),
        Some(r(4))
    );
    assert_eq!(
        tree.certificate(&fx.at(5).id()),
        None,
        "nothing certifies the tip yet"
    );

    // Ancestry.
    let (b2, b5) = (fx.at(2).id(), fx.at(5).id());
    assert_eq!(tree.ancestor_at(&b5, Height::new(2)), Some(b2));
    assert_eq!(tree.ancestor_at(&b2, Height::new(5)), None);
    assert_eq!(tree.is_ancestor(&b2, &b5), Some(true));
    assert_eq!(tree.is_ancestor(&b5, &b2), Some(false));
    let genesis = net.genesis().genesis_id();
    assert_eq!(tree.is_ancestor(&genesis, &b5), Some(true));
    let newest_first: Vec<_> = tree.ancestors(&b5).iter().map(|b| b.id()).collect();
    assert_eq!(
        newest_first,
        ids(&[fx.at(5), fx.at(4), fx.at(3), fx.at(2), fx.at(1)])
    );
    assert_eq!(
        tree.commit_path(&fx.at(3).id()),
        Ok(ids(&[fx.at(1), fx.at(2), fx.at(3)]))
    );
    assert_eq!(tree.children(&genesis), vec![fx.at(1).id()]);
}

#[test]
fn invalid_proposals_change_nothing() {
    let net = net();
    let fx = Fx::new(&net, 2);
    let mut tree = fx.tree();
    let validator = net.block_validator();
    let b1 = fx.at(1);

    let wrong_leader = net.id((net.leader_index(r(1)) + 1) % net.len());
    let events = tree.receive_proposal(fx.proposal(b1), &FixedLeader(wrong_leader), &validator);
    assert!(matches!(
        events.rejected[0].1,
        Rejection::InvalidProposal(ProposalError::WrongLeader { .. })
    ));

    let mut tampered = fx.proposal(b1);
    tampered.block.payload = Payload::new(vec![vec![0xff]]);
    let events = tree.receive_proposal(tampered, &FixedLeader(fx.leader(r(1))), &validator);
    // Signed header, but the payload no longer matches its hash.
    assert!(matches!(
        events.rejected[0].1,
        Rejection::InvalidProposal(ProposalError::Block(_))
    ));

    let mut resigned = fx.proposal(b1);
    resigned.block.header.round = r(9);
    // Same claimed proposer, altered round: the signature no longer matches.
    let events = tree.receive_proposal(resigned, &FixedLeader(fx.leader(r(1))), &validator);
    assert_eq!(
        events.rejected[0].1,
        Rejection::InvalidProposal(ProposalError::BadSignature)
    );
    assert!(tree.is_empty());
    assert_eq!(tree.orphan_count(), 0);
    assert_eq!(tree.fetches_in_flight(), 0);
}

#[test]
fn a_missing_parent_is_fetched_and_the_orphan_connects() {
    let net = net();
    let fx = Fx::new(&net, 5);
    let mut tree = fx.tree();
    fx.grow(&mut tree, 2);

    let events = fx.propose(&mut tree, fx.at(5));
    assert!(events.inserted.is_empty());
    assert!(tree.is_orphan(&fx.at(5).id()));
    assert_eq!(events.fetches.len(), 1);
    assert_eq!(events.fetches[0].block_id, fx.at(4).id());
    assert!(
        events.high_qc_raised,
        "the orphan's verified justify is observed"
    );

    // An ancestor response, newest first, connects in one pass.
    let events = fx.fetched(&mut tree, &[fx.at(4), fx.at(3)]);
    assert_eq!(events.inserted, ids(&[fx.at(3), fx.at(4), fx.at(5)]));
    assert_eq!(
        events.proposals.len(),
        1,
        "the buffered proposal is reported"
    );
    assert_eq!(events.proposals[0].block(), fx.at(5));
    assert_eq!(tree.orphan_count(), 0);
    assert_eq!(tree.fetches_in_flight(), 0);
    assert!(!tree.is_wanted(&fx.at(4).id()));
}

#[test]
fn a_response_in_any_order_connects() {
    let net = net();
    let fx = Fx::new(&net, 6);
    let mut tree = fx.tree();
    fx.grow(&mut tree, 1);
    fx.propose(&mut tree, fx.at(6));
    let events = fx.fetched(&mut tree, &[fx.at(2), fx.at(5), fx.at(3), fx.at(4)]);
    assert_eq!(
        events.inserted,
        ids(&[fx.at(2), fx.at(3), fx.at(4), fx.at(5), fx.at(6)])
    );
}

#[test]
fn fetched_blocks_are_accepted_only_when_wanted() {
    let net = net();
    let fx = Fx::new(&net, 3);
    let mut tree = fx.tree();
    fx.grow(&mut tree, 1);
    let events = fx.fetched(&mut tree, &[fx.at(2)]);
    assert_eq!(
        events.rejected,
        vec![(fx.at(2).id(), Rejection::Unrequested)]
    );
    assert_eq!(tree.len(), 1);

    // A QC for block 2 makes it wanted.
    let events = fx.observe(&mut tree, fx.at(2));
    assert_eq!(events.fetches.len(), 1);
    assert_eq!(events.fetches[0].block_id, fx.at(2).id());
    let events = fx.fetched(&mut tree, &[fx.at(2), fx.at(3)]);
    assert_eq!(events.inserted, ids(&[fx.at(2)]));
    assert_eq!(
        events.rejected,
        vec![(fx.at(3).id(), Rejection::Unrequested)]
    );
    assert!(
        events.proposals.is_empty(),
        "fetched blocks are not proposals"
    );

    // The proposal for a block that arrived by fetch is still reported, once.
    let events = fx.propose(&mut tree, fx.at(2));
    assert_eq!(events.proposals.len(), 1);
    assert!(events.inserted.is_empty());
    let events = fx.propose(&mut tree, fx.at(2));
    assert_eq!(events.rejected, vec![(fx.at(2).id(), Rejection::Duplicate)]);
}

#[test]
fn an_orphan_must_carry_a_justify_that_certifies_its_parent() {
    let net = net();
    let fx = Fx::new(&net, 3);
    let mut tree = fx.tree();
    fx.grow(&mut tree, 1);
    // The leader of round 4 signs a block whose justify is a sub-quorum QC for
    // an unknown parent: buffering it would let a lone leader trigger fetches.
    let parent = fx.at(3);
    let weak = net.qc(parent.round(), parent.id(), [0, 1]);
    let block = net.block(
        &parent.as_parent(),
        ParentCertificate::Quorum(weak),
        r(4),
        Payload::new(vec![vec![1]]),
    );
    let proposal = net.proposal(block, None);
    let events = tree.receive_proposal(
        proposal,
        &FixedLeader(fx.leader(r(4))),
        &net.block_validator(),
    );
    assert!(matches!(
        events.rejected[0].1,
        Rejection::BadJustify(CertError::BelowQuorum { .. })
    ));
    assert_eq!(tree.orphan_count(), 0);
    assert!(events.fetches.is_empty());
}

#[test]
fn one_unrequested_block_per_round() {
    let net = net();
    let fx = Fx::new(&net, 2);
    let mut tree = fx.tree();
    fx.grow(&mut tree, 2);
    let a = fx.child(Some(fx.at(2)), 3, 1);
    let b = fx.child(Some(fx.at(2)), 3, 2);
    assert_eq!(fx.propose(&mut tree, &a).inserted, vec![a.id()]);
    // The leader equivocates: the second block for round 3 is refused...
    assert_eq!(
        fx.propose(&mut tree, &b).rejected,
        vec![(b.id(), Rejection::RoundFull(r(3)))]
    );
    // ...unless a certificate vouches for it, which makes it wanted.
    let events = fx.observe(&mut tree, &b);
    assert_eq!(events.fetches[0].block_id, b.id());
    assert_eq!(fx.propose(&mut tree, &b).inserted, vec![b.id()]);

    // Orphans count against their round too.
    let mut tree = fx.tree();
    fx.grow(&mut tree, 1);
    let c = fx.child(Some(fx.at(2)), 4, 3);
    let d = fx.child(Some(fx.at(2)), 4, 4);
    assert!(fx.propose(&mut tree, &c).rejected.is_empty());
    assert_eq!(
        fx.propose(&mut tree, &d).rejected,
        vec![(d.id(), Rejection::RoundFull(r(4)))]
    );
}

#[test]
fn the_orphan_pool_is_bounded_in_blocks_and_bytes() {
    let net = net();
    let fx = Fx::new(&net, 8);
    let mut tree = fx.tree_with(small(2, 8));
    fx.grow(&mut tree, 1);
    // Children of blocks 3, 5, 7: each orphan wants its own parent.
    for (i, parent) in [3u64, 5, 7].iter().enumerate() {
        let orphan = fx.child(
            Some(fx.at(*parent)),
            parent + 1 + 20,
            10 + u8::try_from(i).unwrap(),
        );
        let events = fx.propose(&mut tree, &orphan);
        if i < 2 {
            assert!(events.rejected.is_empty(), "{events:?}");
        } else {
            assert_eq!(events.rejected, vec![(orphan.id(), Rejection::PoolFull)]);
            assert!(
                events.fetches.is_empty(),
                "a refused orphan fetches nothing"
            );
        }
    }
    assert_eq!(tree.orphan_count(), 2);

    let mut limits = small(100, 8);
    limits.max_orphan_bytes = 10;
    let mut tree = fx.tree_with(limits);
    let orphan = fx.child(Some(fx.at(4)), 5, 1);
    assert_eq!(
        fx.propose(&mut tree, &orphan).rejected,
        vec![(orphan.id(), Rejection::PoolFull)]
    );
    assert_eq!(tree.orphan_bytes(), 0);
}

#[test]
fn fetches_are_bounded_queued_and_retried() {
    let net = net();
    let fx = Fx::new(&net, 6);
    let mut tree = fx.tree_with(small(16, 2));
    let mut requested = Vec::new();
    for v in 3..=6 {
        requested.extend(fx.observe(&mut tree, fx.at(v)).fetches);
    }
    assert_eq!(requested.len(), 2, "two in flight; the rest wait");
    assert_eq!(
        requested.iter().map(|f| f.block_id).collect::<Vec<_>>(),
        ids(&[fx.at(3), fx.at(4)])
    );
    assert!(tree.is_wanted(&fx.at(6).id()));

    // A failed fetch goes to the back of the queue; the next waiting one goes out.
    let events = tree.fetch_failed(requested[0].id);
    assert_eq!(events.fetches.len(), 1);
    assert_eq!(events.fetches[0].block_id, fx.at(5).id());
    assert_ne!(
        events.fetches[0].id, requested[0].id,
        "fetch IDs are not reused"
    );

    // Block 4 arrives (as an orphan: block 3 is still missing); block 6 goes out.
    let events = fx.fetched(&mut tree, &[fx.at(4)]);
    assert!(tree.is_orphan(&fx.at(4).id()));
    assert_eq!(
        events
            .fetches
            .iter()
            .map(|f| f.block_id)
            .collect::<Vec<_>>(),
        ids(&[fx.at(6)])
    );
    assert_eq!(tree.fetches_in_flight(), 2);
}

#[test]
fn identical_certificates_do_not_conflict_and_different_blocks_do() {
    let net = net();
    let fx = Fx::new(&net, 2);
    let certs = net.cert_verifier();
    let mut tree = fx.tree();
    fx.grow(&mut tree, 2);
    let b2 = fx.at(2);
    let full = fx.qc(b2);
    let partial = certs
        .verify_qc(&net.qc(b2.round(), b2.id(), [1, 2, 3]))
        .unwrap();
    assert!(tree.observe_qc(&full).conflict.is_none());
    assert!(tree.observe_qc(&partial).conflict.is_none());

    let rival = fx.child(Some(fx.at(1)), 2, 9);
    let events = fx.observe(&mut tree, &rival);
    let evidence = events.conflict.expect("two QCs for view 2");
    let (a, b) = evidence.qcs().unwrap();
    assert_eq!((a.view, b.view), (r(2), r(2)));
    assert_ne!(a.block_id, b.block_id);
    assert!(
        events.fetches.is_empty(),
        "a conflicting block is not fetched"
    );
    // The index keeps the first certificate.
    assert_eq!(
        tree.qc_for_view(r(2)).map(VerifiedQc::block_id),
        Some(b2.id())
    );
}

#[test]
fn high_qc_rises_only_to_a_strictly_higher_view() {
    let net = net();
    let fx = Fx::new(&net, 4);
    let mut tree = fx.tree();
    assert!(matches!(tree.high_qc(), VerifiedParent::Genesis { .. }));
    assert!(fx.observe(&mut tree, fx.at(3)).high_qc_raised);
    assert!(!fx.observe(&mut tree, fx.at(2)).high_qc_raised);
    assert!(!fx.observe(&mut tree, fx.at(3)).high_qc_raised);
    assert_eq!(tree.high_qc().view(), r(3));
    assert!(fx.observe(&mut tree, fx.at(4)).high_qc_raised);
    assert_eq!(tree.high_qc().block_id(), fx.at(4).id());
}

#[test]
fn blocks_that_cannot_extend_the_committed_tip_are_refused() {
    let net = net();
    let fx = Fx::new(&net, 4);
    let mut tree = fx.tree();
    fx.grow(&mut tree, 3);
    let fork = fx.child(Some(fx.at(1)), 5, 7);
    assert_eq!(fx.propose(&mut tree, &fork).inserted, vec![fork.id()]);

    assert_eq!(
        tree.mark_committed(&fx.at(2).id()),
        Ok(ids(&[fx.at(1), fx.at(2)]))
    );
    assert_eq!(tree.committed().id, fx.at(2).id());
    assert_eq!(tree.extends_committed(&fx.at(3).id()), Some(true));
    assert_eq!(tree.extends_committed(&fork.id()), Some(false));
    assert_eq!(
        tree.commit_path(&fork.id()),
        Err(PathError::ConflictsWithCommitted)
    );
    assert_eq!(
        tree.mark_committed(&fork.id()),
        Err(PathError::ConflictsWithCommitted)
    );

    let on_fork = fx.child(Some(&fork), 6, 8);
    assert_eq!(
        fx.propose(&mut tree, &on_fork).rejected,
        vec![(on_fork.id(), Rejection::ConflictsWithCommitted)]
    );
    let off_committed = fx.child(Some(fx.at(1)), 7, 9);
    assert_eq!(
        fx.propose(&mut tree, &off_committed).rejected,
        vec![(off_committed.id(), Rejection::ConflictsWithCommitted)]
    );
    // An unknown parent at or below the committed height is a fork too: no fetch.
    let behind = fx.child(Some(&fx.child(Some(fx.at(1)), 2, 3)), 8, 4);
    let events = fx.propose(&mut tree, &behind);
    assert_eq!(
        events.rejected,
        vec![(behind.id(), Rejection::ConflictsWithCommitted)]
    );
    assert!(events.fetches.is_empty());
    // The committed chain still grows.
    assert_eq!(
        fx.propose(&mut tree, fx.at(4)).inserted,
        vec![fx.at(4).id()]
    );
    assert_eq!(
        tree.commit_path(&fx.at(4).id()),
        Ok(ids(&[fx.at(3), fx.at(4)]))
    );
    assert_eq!(
        tree.commit_path(&fx.child(Some(fx.at(4)), 9, 1).id()),
        Err(PathError::Missing(fx.child(Some(fx.at(4)), 9, 1).id()))
    );
}

#[test]
fn pruning_keeps_the_committed_chain_its_descendants_and_kept_blocks() {
    let net = net();
    let fx = Fx::new(&net, 6);
    let mut tree = fx.tree();
    fx.grow(&mut tree, 6);
    let fork = fx.child(Some(fx.at(2)), 7, 1);
    fx.propose(&mut tree, &fork);
    let orphan = fx.child(Some(&fx.child(Some(fx.at(1)), 8, 2)), 9, 3);
    fx.propose(&mut tree, &orphan);
    tree.mark_committed(&fx.at(4).id()).unwrap();

    // Keep the block at height 2 (say, the locked block): the root stops there.
    let removed = tree.prune(Height::new(3), &[fx.at(2).id()]);
    assert_eq!(removed, 2, "block 1 and the fork");
    assert_eq!(tree.root().id, fx.at(2).id());
    assert!(tree.get(&fork.id()).is_none());
    assert_eq!(
        tree.orphan_count(),
        0,
        "the orphan descended from below the tip"
    );

    let removed = tree.prune(Height::new(4), &[]);
    assert_eq!(removed, 2);
    assert_eq!(tree.root().id, fx.at(4).id());
    for v in 4..=6 {
        assert!(tree.get(&fx.at(v).id()).is_some(), "block {v} kept");
    }
    assert_eq!(
        tree.ancestors(&fx.at(6).id()).len(),
        2,
        "down to the root, exclusive"
    );
    // Retention cannot pass the committed tip.
    tree.prune(Height::new(100), &[]);
    assert_eq!(tree.root().id, fx.at(4).id());
    // Below the root, nothing attaches or gets fetched.
    let stale = fx.child(Some(fx.at(2)), 10, 5);
    let events = fx.propose(&mut tree, &stale);
    assert!(matches!(
        events.rejected[0].1,
        Rejection::NotAboveRoot { .. }
    ));
    assert!(fx.observe(&mut tree, fx.at(3)).fetches.is_empty());
    // The tree keeps working above the new root.
    assert_eq!(
        tree.parent_ref(&fx.at(4).id()).map(|p| p.height),
        Some(Height::new(4))
    );
    let extension = fx.child(Some(fx.at(6)), 11, 6);
    assert_eq!(
        fx.propose(&mut tree, &extension).inserted,
        vec![extension.id()]
    );
}

#[test]
fn certificate_proof_tampering_cannot_smuggle_a_fetch() {
    // A justify with a valid bitmap but a forged signature is a bad justify.
    let net = net();
    let fx = Fx::new(&net, 3);
    let mut tree = fx.tree();
    let parent = fx.at(3);
    let mut qc = net.full_qc(parent.round(), parent.id());
    let CertificateProof::Individual(sigs) = &mut qc.proof;
    sigs[0] = sigs[1];
    let block = net.block(
        &parent.as_parent(),
        ParentCertificate::Quorum(qc),
        r(4),
        Payload::new(vec![vec![1]]),
    );
    let events = tree.receive_proposal(
        net.proposal(block, None),
        &FixedLeader(fx.leader(r(4))),
        &net.block_validator(),
    );
    assert!(matches!(
        events.rejected[0].1,
        Rejection::BadJustify(CertError::BadSignature { .. })
    ));
    assert!(events.fetches.is_empty());
}

#[test]
fn an_orphan_justify_for_another_block_cannot_point_a_fetch_elsewhere() {
    // The leader signs a block naming an unknown parent but carrying a valid
    // QC for some other block. The QC must certify the named parent, or a
    // lone leader could make every node fetch an arbitrary ID.
    let net = net();
    let fx = Fx::new(&net, 3);
    let mut tree = fx.tree();
    let claimed_parent = fx.child(Some(fx.at(2)), 3, 7);
    let other = fx.at(3);
    let mut header = fx.child(Some(&claimed_parent), 4, 1).to_block();
    header.header.justify = ParentCertificate::Quorum(net.full_qc(other.round(), other.id()));
    let events = tree.receive_proposal(
        net.proposal(header, None),
        &FixedLeader(fx.leader(r(4))),
        &net.block_validator(),
    );
    assert!(matches!(
        events.rejected[0].1,
        Rejection::BadJustify(CertError::WrongBlock { .. })
    ));
    assert!(events.fetches.is_empty());
    assert!(!tree.is_wanted(&claimed_parent.id()));
}
