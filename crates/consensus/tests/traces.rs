//! E2.5: protocol traces through the reducer. Each lock-updating or
//! committing transition gets a positive multi-view trace and a near-miss
//! negative trace, with the expected outcome taken from `docs/protocol.md`
//! (rule and lemma cited per test), not from the code's own predicates.
//!
//! Certificates are either assembled from what honest reducers actually
//! signed (the TLC replay), or signed by validators other than the node under
//! test, so a fixture never puts words in the tested node's mouth.

mod harness;
mod solo;

use harness::Leaders;
use sagittarius_consensus::Effect;
use sagittarius_testkit::TestNetwork;
use sagittarius_types::{
    BlockId, CertError, ConsensusMsg, ParentCertificate, Payload, QuorumCertificate, RequestId,
    Round, SyncResponse, TimeoutCertificate, ValidatedBlock,
};
use solo::{Solo, votes};

fn r(view: u64) -> Round {
    Round::new(view)
}

fn net() -> TestNetwork {
    TestNetwork::new(&[1, 1, 1, 1])
}

/// A block at `round` on `parent` (genesis if `None`) with the given justify.
fn block(
    net: &TestNetwork,
    parent: Option<&ValidatedBlock>,
    justify: ParentCertificate,
    round: u64,
    tag: u8,
) -> ValidatedBlock {
    let parent = parent.map_or_else(|| net.genesis_parent(), ValidatedBlock::as_parent);
    let raw = net.block(&parent, justify, r(round), Payload::new(vec![vec![tag]]));
    net.block_validator().validate_block(raw, &parent).unwrap()
}

/// Validators other than `me`: together they hold quorum (3 of 4).
fn others(net: &TestNetwork, me: usize) -> Vec<usize> {
    (0..net.len()).filter(|&i| i != me).collect()
}

fn qc(net: &TestNetwork, b: &ValidatedBlock, me: usize) -> QuorumCertificate {
    net.qc(b.round(), b.id(), others(net, me))
}

fn justified_by(net: &TestNetwork, b: &ValidatedBlock, me: usize) -> ParentCertificate {
    ParentCertificate::Quorum(qc(net, b, me))
}

fn tc(net: &TestNetwork, view: u64, me: usize) -> TimeoutCertificate {
    net.tc(r(view), others(net, me))
}

fn fetch_of(effects: &[Effect], target: BlockId) -> RequestId {
    effects
        .iter()
        .find_map(|e| match e {
            Effect::FetchAncestors {
                fetch, block_id, ..
            } if *block_id == target => Some(RequestId::new(fetch.get())),
            _ => None,
        })
        .expect("the missing block is fetched")
}

fn sync(request_id: RequestId, blocks: &[&ValidatedBlock]) -> ConsensusMsg {
    ConsensusMsg::SyncResponse(SyncResponse {
        request_id,
        blocks: blocks.iter().map(|b| b.to_block()).collect(),
        tip_qc: None,
        certificates: Vec::new(),
    })
}

// ----- TLC `nolock.cfg` counterexample ------------------------------------

/// The counterexample TLC reports for `spec/tla/nolock.cfg` (vote rule without
/// the lock), replayed with the lock through three honest reducers h1, h2, h3
/// and a Byzantine z1 that signs anything. Validators have power 1, so a
/// certificate needs two honest votes plus z1.
///
/// TLC trace (block Bv is the model's `<<v, 1>>`, proposed in view v):
///
/// 1. h1 votes B1 (on genesis).
/// 2. h1 votes B3 (on genesis).
/// 3. h2 votes B1, forming `QC_1`.
/// 4. h2 votes B2 (on `QC_1`).
/// 5. h3 votes B2, forming `QC_2`: B1 commits.
/// 6. h2 votes B3 although locked on `QC_1`, forming `QC_3`.
/// 7. h3 votes B4 (on `QC_3`).
/// 8. h1 votes B4, forming `QC_4`: B3 commits, conflicting with B1.
///
/// The model omits view entry, so the reducers see these steps in an order
/// their entry rules allow (step 2 needs `TC_2`, which needs h2 and h3 to time
/// out view 2 after voting, as O1 permits). Every certificate below is
/// assembled from what the reducers actually signed, plus z1. V2 must refuse
/// step 6 for h2 (and h3), after which `QC_3` cannot be formed and B3 never
/// commits.
#[test]
fn the_tlc_no_lock_counterexample_is_refused_by_the_lock() {
    let net = net();
    let validator = net.block_validator();
    let leaders = Leaders(&net);
    let certs = net.cert_verifier();
    let z1 = 3;
    let mut h1 = Solo::new(&net, &validator, &leaders, 0);
    let mut h2 = Solo::new(&net, &validator, &leaders, 1);
    let mut h3 = Solo::new(&net, &validator, &leaders, 2);
    let assemble_qc = |votes: Vec<sagittarius_types::Vote>| {
        let verified: Vec<_> = votes
            .iter()
            .map(|v| certs.verify_vote(v).unwrap())
            .collect();
        certs.assemble_qc(&verified)
    };

    // Steps 1 and 3: h1 and h2 vote B1; with z1 that is QC_1.
    let b1 = block(&net, None, ParentCertificate::Genesis, 1, 1);
    assert_eq!(votes(&h1.propose(&b1)), vec![(r(1), b1.id())]);
    assert_eq!(votes(&h2.propose(&b1)), vec![(r(1), b1.id())]);
    let qc1 = assemble_qc(vec![
        h1.vote_in(1).unwrap(),
        h2.vote_in(1).unwrap(),
        net.vote(z1, r(1), b1.id()),
    ])
    .unwrap();

    // Steps 4 and 5: h2 and h3 vote B2 (justified by QC_1) and lock on QC_1.
    // h3 never saw B1: it fetches it, without voting for it, as in the model.
    let b2 = block(
        &net,
        Some(&b1),
        ParentCertificate::Quorum(qc1.qc().clone()),
        2,
        2,
    );
    assert_eq!(votes(&h2.propose(&b2)), vec![(r(2), b2.id())]);
    let effects = h3.propose(&b2);
    assert!(votes(&effects).is_empty());
    let effects = h3.deliver(sync(fetch_of(&effects, b1.id()), &[&b1]));
    assert_eq!(votes(&effects), vec![(r(2), b2.id())]);
    assert_eq!((h2.locked_view(), h3.locked_view()), (1, 1));
    let qc2 = assemble_qc(vec![
        h2.vote_in(2).unwrap(),
        h3.vote_in(2).unwrap(),
        net.vote(z1, r(2), b2.id()),
    ])
    .unwrap();

    // h2 and h3 time out view 2 after voting (O1); with z1 that is TC_2.
    h2.fire_view_timer();
    h3.fire_view_timer();
    let timeouts: Vec<_> = [
        h2.timeout_in(2).unwrap(),
        h3.timeout_in(2).unwrap(),
        net.timeout(z1, r(2)),
    ]
    .iter()
    .map(|t| certs.verify_timeout(t).unwrap())
    .collect();
    let tc2 = certs.assemble_tc(&timeouts).unwrap();

    // Step 5's consequence: QC_1 and QC_2 are consecutive, so B1 is final (C1).
    h2.observe_qc(qc2.qc().clone());
    h3.observe_qc(qc2.qc().clone());
    assert_eq!(h2.finalized(), vec![b1.id()]);
    assert_eq!(h3.finalized(), vec![b1.id()]);

    // Step 2: h1, locked on genesis, votes B3: a block on genesis in view 3,
    // carrying TC_2 as its entry evidence.
    let b3 = block(&net, None, ParentCertificate::Genesis, 3, 3);
    let b3_proposal = |h: &mut Solo<'_>| h.propose_with(&b3, Some(tc2.tc().clone()));
    assert_eq!(votes(&b3_proposal(&mut h1)), vec![(r(3), b3.id())]);

    // Step 6: h2 is in view 3 and has not voted in it, so only the lock can
    // stop it: justify view 0 is below its lock at view 1. Same for h3. The
    // block is stored (its finality is not yet durable), so the refusal is
    // V2's, not the block tree's.
    for h in [&mut h2, &mut h3] {
        assert_eq!(h.state.current_view(), r(3));
        assert_eq!(h.state.safety().durable().last_voted_view(), r(2));
        assert!(votes(&b3_proposal(h)).is_empty(), "V2 must refuse B3");
        assert!(h.state.tree().get(&b3.id()).is_some());
        assert_eq!(h.vote_in(3), None);
        assert_eq!(h.locked_view(), 1, "the lock never moves back");
    }

    // Steps 7 and 8 need QC_3, but only h1 and z1 signed B3: 2 of 3.
    assert_eq!(
        assemble_qc(vec![h1.vote_in(3).unwrap(), net.vote(z1, r(3), b3.id())]),
        Err(CertError::BelowQuorum {
            power: 2,
            quorum: 3
        })
    );
    // No honest node finalizes B3; the committed prefixes agree.
    assert!(h1.finalized().is_empty());
    for h in [&h2, &h3] {
        assert_eq!(h.finalized(), vec![b1.id()]);
        assert!(!h.halted());
    }
}

/// Near miss for step 6: a validator that voted B1 but never voted B2 holds
/// no lock above genesis, and the protocol lets it vote B3. The refusal above
/// is therefore the lock's, not some other rule's.
#[test]
fn the_tlc_trace_near_miss_an_unlocked_validator_votes_for_the_fork() {
    let net = net();
    let validator = net.block_validator();
    let leaders = Leaders(&net);
    let me = 1;
    let mut h = Solo::new(&net, &validator, &leaders, me);
    let b1 = block(&net, None, ParentCertificate::Genesis, 1, 1);
    let b2 = block(&net, Some(&b1), justified_by(&net, &b1, me), 2, 2);
    // The locked twin votes B1 and B2, so it locks on QC_1.
    h.propose(&b1);
    let effects = h.propose(&b2);
    assert_eq!(votes(&effects).len(), 1, "votes B2 in view 2");
    // The unlocked one votes B1 and only observes QC_2 (from sync, say):
    // high_qc 2, lock still 0, because locks move only when voting
    // (derivation 2).
    let mut fresh = Solo::new(&net, &validator, &leaders, me);
    fresh.propose(&b1);
    fresh.observe_qc(qc(&net, &b2, me));
    assert_eq!(fresh.locked_view(), 0);
    let b3 = block(&net, None, ParentCertificate::Genesis, 3, 3);
    let effects = fresh.propose_with(&b3, Some(tc(&net, 2, me)));
    assert_eq!(votes(&effects), vec![(r(3), b3.id())]);
    // ...while the locked twin refuses it.
    let effects = h.propose_with(&b3, Some(tc(&net, 2, me)));
    assert!(votes(&effects).is_empty());
}

// ----- V2: the lock ----------------------------------------------------------

/// V2 positive (protocol "Transition table", V2; derivation 2): across views
/// with a failed view in between, each vote moves the lock to the proposal's
/// justify, and only when voting. Near miss at the boundary: a justify one
/// view below the lock is refused, one equal to the lock is accepted and
/// leaves it unchanged.
#[test]
fn the_lock_follows_each_voted_justify_across_a_view_change() {
    let net = net();
    let validator = net.block_validator();
    let leaders = Leaders(&net);
    let me = solo::follower(&net);
    let mut n = Solo::new(&net, &validator, &leaders, me);
    let b1 = block(&net, None, ParentCertificate::Genesis, 1, 1);
    let b2 = block(&net, Some(&b1), justified_by(&net, &b1, me), 2, 2);
    let b3 = block(&net, Some(&b2), justified_by(&net, &b2, me), 3, 3);
    for (b, lock) in [(&b1, 0), (&b2, 1), (&b3, 2)] {
        assert_eq!(votes(&n.propose(b)), vec![(b.round(), b.id())]);
        assert_eq!(n.locked_view(), lock);
    }
    // View 4 fails; b5 enters view 5 with TC_4 and is justified by QC_3.
    let b5 = block(&net, Some(&b3), justified_by(&net, &b3, me), 5, 5);
    assert_eq!(
        votes(&n.propose_with(&b5, Some(tc(&net, 4, me)))),
        vec![(r(5), b5.id())]
    );
    assert_eq!(n.locked_view(), 3);

    // Near miss below: justified by QC_2, one view under the lock. Refused.
    let low = block(&net, Some(&b2), justified_by(&net, &b2, me), 6, 6);
    n.propose_with(&low, Some(tc(&net, 5, me)));
    assert_eq!(n.vote_in(6), None, "justify 2 < lock 3");
    assert_eq!(n.locked_view(), 3);
    // Boundary: justified by QC_3, equal to the lock. Accepted; lock stays.
    let equal = block(&net, Some(&b3), justified_by(&net, &b3, me), 7, 7);
    assert_eq!(
        votes(&n.propose_with(&equal, Some(tc(&net, 6, me)))),
        vec![(r(7), equal.id())]
    );
    assert_eq!(n.locked_view(), 3);
    assert_eq!(n.state.safety().durable().locked_qc().block_id(), b3.id());
}

/// Derivation 2: an observed certificate raises `high_qc` but never the lock.
/// Positive: a node that only observed `QC_2` still votes for a proposal
/// justified by `QC_1`. Near miss: a node that voted for B3 (justified by `QC_2`)
/// is locked on `QC_2` and refuses the same proposal.
#[test]
fn an_observed_certificate_raises_high_qc_but_not_the_lock() {
    let net = net();
    let validator = net.block_validator();
    let leaders = Leaders(&net);
    let me = solo::follower(&net);
    let b1 = block(&net, None, ParentCertificate::Genesis, 1, 1);
    let b2 = block(&net, Some(&b1), justified_by(&net, &b1, me), 2, 2);
    let b3 = block(&net, Some(&b2), justified_by(&net, &b2, me), 3, 3);
    // Round 4 on B1 (justified by QC_1); views 2 and 3 failed for its leader.
    let late = block(&net, Some(&b1), justified_by(&net, &b1, me), 4, 4);

    let mut observer = Solo::new(&net, &validator, &leaders, me);
    observer.propose(&b1);
    observer.observe_qc(qc(&net, &b2, me));
    assert_eq!(observer.state.tree().high_qc().view(), r(2));
    assert_eq!(observer.locked_view(), 0);
    let effects = observer.propose_with(&late, Some(tc(&net, 3, me)));
    assert_eq!(votes(&effects), vec![(r(4), late.id())]);

    let mut voter = Solo::new(&net, &validator, &leaders, me);
    for b in [&b1, &b2, &b3] {
        voter.propose(b);
    }
    assert_eq!(voter.locked_view(), 2);
    let effects = voter.propose_with(&late, Some(tc(&net, 3, me)));
    assert!(votes(&effects).is_empty(), "justify 1 < lock 2");
}

// ----- C1: the commit rule -----------------------------------------------------

/// The chain B1 (view 1), B2 (view 2), view 3 failed, B4 (view 4, justified
/// by `QC_2`, entering with `TC_3`), B5 (view 5, justified by `QC_4`). Positive
/// (C1, safety theorem): B2's certificate (B4's justify) with B2's justify
/// `QC_1` commits B1; `QC_5` for B5 with B5's justify `QC_4` commits B4 and its
/// uncommitted ancestor B2, in height order. B4's own certificate commits
/// nothing: `QC_2` and `QC_4` are not consecutive.
#[test]
fn commits_follow_consecutive_certificates_and_include_ancestors_in_height_order() {
    let net = net();
    let validator = net.block_validator();
    let leaders = Leaders(&net);
    let me = solo::follower(&net);
    let mut n = Solo::new(&net, &validator, &leaders, me);
    let b1 = block(&net, None, ParentCertificate::Genesis, 1, 1);
    let b2 = block(&net, Some(&b1), justified_by(&net, &b1, me), 2, 2);
    let b4 = block(&net, Some(&b2), justified_by(&net, &b2, me), 4, 4);
    let b5 = block(&net, Some(&b4), justified_by(&net, &b4, me), 5, 5);
    n.propose(&b1);
    n.propose(&b2);
    assert!(n.finalized().is_empty(), "nothing certifies B2 yet");
    n.propose_with(&b4, Some(tc(&net, 3, me)));
    assert_eq!(n.finalized(), vec![b1.id()], "QC_1, QC_2 consecutive");
    n.propose(&b5);
    assert_eq!(
        n.finalized(),
        vec![b1.id()],
        "QC_2, QC_4 are not consecutive"
    );
    n.observe_qc(qc(&net, &b5, me));
    assert_eq!(n.finalized(), vec![b1.id(), b2.id(), b4.id()]);
    let batches: Vec<Vec<BlockId>> = n
        .history
        .iter()
        .filter_map(|e| match e {
            Effect::PersistFinality { record, .. } => {
                Some(record.blocks.iter().map(ValidatedBlock::id).collect())
            }
            _ => None,
        })
        .collect();
    assert_eq!(batches, vec![vec![b1.id()], vec![b2.id(), b4.id()]]);
    let applied: Vec<BlockId> = n
        .persist_finality()
        .into_iter()
        .filter_map(|e| match e {
            Effect::ApplyCommitted { blocks, .. } => Some(blocks),
            _ => None,
        })
        .flatten()
        .map(|b| b.id())
        .collect();
    assert_eq!(applied, vec![b1.id(), b2.id(), b4.id()]);
}

/// Near miss for C1: the same chain, but B5 is proposed in view 6 (view 5
/// failed), so its justify `QC_4` and its own `QC_6` are not consecutive. B4 must
/// not commit; only B1 does.
#[test]
fn a_certified_child_two_views_later_does_not_commit() {
    let net = net();
    let validator = net.block_validator();
    let leaders = Leaders(&net);
    let me = solo::follower(&net);
    let mut n = Solo::new(&net, &validator, &leaders, me);
    let b1 = block(&net, None, ParentCertificate::Genesis, 1, 1);
    let b2 = block(&net, Some(&b1), justified_by(&net, &b1, me), 2, 2);
    let b4 = block(&net, Some(&b2), justified_by(&net, &b2, me), 4, 4);
    let b6 = block(&net, Some(&b4), justified_by(&net, &b4, me), 6, 6);
    n.propose(&b1);
    n.propose(&b2);
    n.propose_with(&b4, Some(tc(&net, 3, me)));
    n.propose_with(&b6, Some(tc(&net, 5, me)));
    n.observe_qc(qc(&net, &b6, me));
    assert_eq!(n.finalized(), vec![b1.id()]);
}

/// C1 waits on missing ancestors ("Commit check", C1): a node that only sees
/// `QC_5` fetches B5 and its ancestors; the commits fire once they connect.
/// Near miss: an ancestor response that stops short of a stored block commits
/// nothing yet.
#[test]
fn a_commit_waits_for_missing_ancestors_and_fires_when_they_arrive() {
    let net = net();
    let validator = net.block_validator();
    let leaders = Leaders(&net);
    let me = solo::follower(&net);
    let b1 = block(&net, None, ParentCertificate::Genesis, 1, 1);
    let b2 = block(&net, Some(&b1), justified_by(&net, &b1, me), 2, 2);
    let b4 = block(&net, Some(&b2), justified_by(&net, &b2, me), 4, 4);
    let b5 = block(&net, Some(&b4), justified_by(&net, &b4, me), 5, 5);

    for complete in [false, true] {
        let mut n = Solo::new(&net, &validator, &leaders, me);
        let effects = n.observe_qc(qc(&net, &b5, me));
        let request = fetch_of(&effects, b5.id());
        let response: Vec<&ValidatedBlock> = if complete {
            vec![&b5, &b4, &b2, &b1]
        } else {
            vec![&b5, &b4, &b2]
        };
        n.deliver(sync(request, &response));
        if complete {
            assert_eq!(n.finalized(), vec![b1.id(), b2.id(), b4.id()]);
        } else {
            assert!(n.finalized().is_empty(), "B1 missing: B2 cannot attach");
            assert!(n.state.tree().is_orphan(&b2.id()));
            assert!(
                n.state.tree().is_wanted(&b1.id()),
                "and B1 is being fetched"
            );
        }
    }
}

// ----- H1: halting ----------------------------------------------------------

/// H1 on a commit that does not extend the committed tip, possible only
/// beyond the fault bound. B1 commits through B2's certificate. A fork X on
/// genesis (view 3, entering with `TC_2`) and its child Y (view 4, justified by
/// `QC_3(X)`) were stored before that; `QC_4(Y)` would commit X, which conflicts
/// with B1. Near miss: `QC_3(X)` alone certifies the fork but commits nothing
/// (its justify is genesis, not view 2), so it must not halt.
#[test]
fn a_commit_that_would_replace_finalized_history_halts_the_node() {
    let net = net();
    let validator = net.block_validator();
    let leaders = Leaders(&net);
    let me = solo::follower(&net);
    let b1 = block(&net, None, ParentCertificate::Genesis, 1, 1);
    let b2 = block(&net, Some(&b1), justified_by(&net, &b1, me), 2, 2);
    let x = block(&net, None, ParentCertificate::Genesis, 3, 3);
    let y = block(&net, Some(&x), justified_by(&net, &x, me), 4, 4);

    let mut n = Solo::new(&net, &validator, &leaders, me);
    n.propose(&b1);
    n.propose(&b2);
    n.propose_with(&x, Some(tc(&net, 2, me)));
    n.propose(&y);
    assert!(
        n.state.tree().get(&y.id()).is_some(),
        "fork stored before any commit"
    );
    n.observe_qc(qc(&net, &b2, me));
    assert_eq!(n.finalized(), vec![b1.id()]);
    // Near miss: X certified (already, by Y's justify) commits nothing.
    assert!(!n.halted());
    let effects = n.observe_qc(qc(&net, &x, me));
    assert!(!effects.iter().any(|e| matches!(e, Effect::Halted(_))));
    // QC_4(Y): Y's justify is QC_3 and 3 + 1 = 4, so X would commit.
    let effects = n.observe_qc(qc(&net, &y, me));
    let evidence = effects
        .iter()
        .find_map(|e| match e {
            Effect::Halted(evidence) => Some(evidence.clone()),
            _ => None,
        })
        .expect("conflicting commit halts");
    assert_eq!(
        evidence.commit(),
        Some((b1.height(), b1.id(), x.id())),
        "evidence names the finalized block and the conflicting one"
    );
    assert_eq!(n.finalized(), vec![b1.id()], "X is never finalized");
    assert!(n.state.safety().durable().halt().is_some());
}

/// H1 on two QCs for one view and different blocks, with the near miss the
/// verification matrix asks for: the same block certified twice by different
/// signer sets is not a conflict.
#[test]
fn only_certificates_for_different_blocks_in_one_view_halt() {
    let net = net();
    let validator = net.block_validator();
    let leaders = Leaders(&net);
    let me = solo::follower(&net);
    let b1 = block(&net, None, ParentCertificate::Genesis, 1, 1);
    let rival = block(&net, None, ParentCertificate::Genesis, 1, 9);
    let mut n = Solo::new(&net, &validator, &leaders, me);
    n.propose(&b1);
    let signers = others(&net, me);
    let all: Vec<usize> = (0..net.len()).collect();
    n.observe_qc(net.qc(r(1), b1.id(), signers.clone()));
    n.observe_qc(net.qc(r(1), b1.id(), all));
    assert!(!n.halted(), "same block, different signers");
    n.observe_qc(net.qc(r(1), rival.id(), signers));
    assert!(n.halted());
}
