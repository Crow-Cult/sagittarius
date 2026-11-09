//! Generated input sequences against tight limits: the same inputs give the
//! same tree and events, and the tree's structure stays sound after every
//! input.

mod common;

use std::cell::RefCell;

use common::Fx;
use proptest::prelude::*;
use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};
use sagittarius_consensus::{BlockTree, FetchRequest, TreeEvents, TreeLimits};
use sagittarius_testkit::TestNetwork;
use sagittarius_types::{Block, BlockId, Height, ValidatedBlock};

const LIMITS: TreeLimits = TreeLimits {
    max_orphans: 3,
    max_orphan_bytes: 1 << 20,
    max_fetches: 2,
    max_unrequested_per_round: 1,
};

#[derive(Clone, Debug)]
enum Op {
    /// Propose chain blocks 1..=k in order.
    Grow(usize),
    Propose(usize),
    Fetched(Vec<usize>),
    Observe(usize),
    FailFetch(usize),
    Commit(usize),
    Prune(u64, Option<usize>),
}

/// The chain (rounds 1..=8), plus forks off it and off genesis at later rounds.
fn pool(fx: &Fx<'_>) -> Vec<ValidatedBlock> {
    let mut blocks: Vec<_> = fx.chain.clone();
    blocks.push(fx.child(None, 9, 1));
    // Rivals in rounds 3 and 5: certifying both halves of a pair is H1.
    for v in [3u64, 5] {
        blocks.push(fx.child(Some(fx.at(v - 1)), v, 50));
    }
    for v in 2..=7u64 {
        let tag = u8::try_from(v).unwrap();
        let fork = fx.child(Some(fx.at(v - 1)), v + 10, tag);
        blocks.push(fx.child(Some(&fork), v + 20, tag));
        blocks.push(fork);
    }
    blocks
}

/// Pool entries 0..8 are the chain; proposals and commits favour it so runs
/// get deep enough to commit and prune.
fn op(n: usize) -> impl Strategy<Value = Op> {
    prop_oneof![
        2 => (1..=8usize).prop_map(Op::Grow),
        3 => (0..8usize).prop_map(Op::Propose),
        3 => (0..n).prop_map(Op::Propose),
        3 => proptest::collection::vec(0..n, 1..5).prop_map(Op::Fetched),
        3 => (0..n).prop_map(Op::Observe),
        1 => any::<usize>().prop_map(Op::FailFetch),
        2 => (0..8usize).prop_map(Op::Commit),
        2 => (0u64..9, proptest::option::of(0..n)).prop_map(|(h, k)| Op::Prune(h, k)),
    ]
}

/// Signed material for each pool block, made once.
struct Signed {
    proposals: Vec<sagittarius_types::Proposal>,
    qcs: Vec<sagittarius_types::VerifiedQc>,
}

/// Runs `ops`, calling `inspect` after each with the tree and its events.
fn run(
    fx: &Fx<'_>,
    pool: &[ValidatedBlock],
    signed: &Signed,
    ops: &[Op],
    mut inspect: impl FnMut(usize, &Op, &BlockTree, &TreeEvents) -> Result<(), TestCaseError>,
) -> Result<(BlockTree, Vec<TreeEvents>), TestCaseError> {
    let validator = fx.net.block_validator();
    let mut tree = fx.tree_with(LIMITS);
    let mut fetches: Vec<FetchRequest> = Vec::new();
    let mut log = Vec::new();
    // Each call is checked on its own, so `Grow` becomes single proposals.
    let ops: Vec<Op> = ops
        .iter()
        .flat_map(|op| match op {
            Op::Grow(k) => (0..*k).map(Op::Propose).collect(),
            other => vec![other.clone()],
        })
        .collect();
    for (step, op) in ops.iter().enumerate() {
        let events = match op {
            Op::Grow(_) => unreachable!("expanded before running"),
            Op::Propose(i) => tree.receive_proposal(
                signed.proposals[*i].clone(),
                &common::NetRule(fx.net),
                &validator,
            ),
            Op::Fetched(indices) => {
                let blocks: Vec<Block> = indices.iter().map(|&i| pool[i].to_block()).collect();
                tree.receive_fetched(blocks, &common::NetRule(fx.net), &validator)
            }
            Op::Observe(i) => tree.observe_qc(&signed.qcs[*i]),
            Op::FailFetch(k) if !fetches.is_empty() => {
                let fetch = fetches[k % fetches.len()].id;
                tree.fetch_failed(fetch)
            }
            Op::FailFetch(_) => TreeEvents::default(),
            Op::Commit(i) => {
                let _ = tree.mark_committed(&pool[*i].id());
                TreeEvents::default()
            }
            Op::Prune(h, keep) => {
                let keep: Vec<BlockId> = keep.iter().map(|&k| pool[k].id()).collect();
                tree.prune(Height::new(*h), &keep);
                TreeEvents::default()
            }
        };
        fetches.extend(events.fetches.iter().copied());
        inspect(step, op, &tree, &events)?;
        log.push(events);
    }
    Ok((tree, log))
}

/// Structural invariants after one input.
struct Checker {
    high: sagittarius_types::Round,
    fetch_ids: Vec<sagittarius_types::FetchId>,
}

impl Checker {
    fn check(
        &mut self,
        step: usize,
        op: &Op,
        tree: &BlockTree,
        events: &TreeEvents,
    ) -> Result<(), TestCaseError> {
        let root = tree.root();
        for id in tree.block_ids() {
            let block = tree.get(&id).unwrap();
            if id != root.id {
                let parent = block.header().parent_id;
                prop_assert!(
                    parent == root.id || tree.get(&parent).is_some(),
                    "step {step} {op:?}: parent of a stored block missing"
                );
                prop_assert!(block.height() > root.height);
            }
            prop_assert!(!tree.is_orphan(&id));
        }
        prop_assert!(tree.orphan_count() <= LIMITS.max_orphans);
        prop_assert!(tree.orphan_bytes() <= LIMITS.max_orphan_bytes);
        prop_assert!(tree.fetches_in_flight() <= LIMITS.max_fetches);
        prop_assert!(tree.parent_ref(&tree.committed().id).is_some());
        prop_assert_eq!(tree.is_ancestor(&root.id, &tree.committed().id), Some(true));
        prop_assert!(tree.high_qc().view() >= self.high, "high_qc fell");
        self.high = tree.high_qc().view();

        for (i, id) in events.inserted.iter().enumerate() {
            if let Some(block) = tree.get(id) {
                let parent = block.header().parent_id;
                prop_assert!(
                    !events.inserted[i + 1..].contains(&parent),
                    "child reported before its parent"
                );
                prop_assert_eq!(tree.extends_committed(id), Some(true));
            }
        }
        for proposal in &events.proposals {
            prop_assert!(
                tree.get(&proposal.block().id()).is_some(),
                "reported proposal not stored"
            );
        }
        for fetch in &events.fetches {
            prop_assert!(tree.get(&fetch.block_id).is_none());
            prop_assert!(!self.fetch_ids.contains(&fetch.id), "fetch ID reused");
            self.fetch_ids.push(fetch.id);
        }
        Ok(())
    }
}

#[test]
fn generated_inputs_are_deterministic_and_keep_the_tree_sound() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let fx = Fx::new(&net, 8);
    let pool = pool(&fx);
    let signed = Signed {
        proposals: pool.iter().map(|b| fx.proposal(b)).collect(),
        qcs: pool.iter().map(|b| fx.qc(b)).collect(),
    };
    let seen = RefCell::new([0usize; 7]);
    let strategy = proptest::collection::vec(op(pool.len()), 0..32);
    // A fixed seed keeps the coverage counts below stable in CI.
    TestRunner::new_with_rng(
        Config::with_cases(32),
        TestRng::deterministic_rng(RngAlgorithm::ChaCha),
    )
    .run(&strategy, |ops| {
        let mut checker = Checker {
            high: sagittarius_types::Round::ZERO,
            fetch_ids: Vec::new(),
        };
        let first = run(&fx, &pool, &signed, &ops, |s, o, t, e| {
            checker.check(s, o, t, e)
        })?;
        let second = run(&fx, &pool, &signed, &ops, |_, _, _, _| Ok(()))?;
        prop_assert_eq!(&first, &second);
        let mut seen = seen.borrow_mut();
        let (tree, log) = first;
        for events in &log {
            seen[0] += events.inserted.len();
            seen[1] += usize::from(events.inserted.len() > 1);
            seen[2] += events.fetches.len();
            seen[3] += usize::from(events.conflict.is_some());
            seen[4] += events.rejected.len();
            seen[6] += events
                .rejected
                .iter()
                .filter(|(_, r)| *r == sagittarius_consensus::Rejection::ConflictsWithCommitted)
                .count();
        }
        seen[5] += usize::from(tree.root().height > Height::ZERO);
        Ok(())
    })
    .unwrap();
    let seen = seen.into_inner();
    eprintln!("coverage: {seen:?}");
    assert!(
        seen.iter().all(|&n| n > 0),
        "uncovered: inserted, orphan chains connected, fetches, conflicts, rejections, prunes, \
         committed conflicts = {seen:?}"
    );
}
