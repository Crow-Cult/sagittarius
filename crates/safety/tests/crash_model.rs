//! Generated runs of authorizations, journal writes (with faults), signatures,
//! deliveries, stale completions, halts, and crashes. After every run: no two
//! conflicting signatures exist, every signature was preceded by a durable
//! record of its exact statement, and acknowledged state never went backwards.

mod common;

use std::cell::RefCell;
use std::collections::VecDeque;

use common::{Blocks, Node, decoded, r};
use proptest::prelude::*;
use proptest::test_runner::{Config, TestRunner};
use sagittarius_safety::{Authorization, DurableIntent, HaltEvidence, Refusal, SafetyIntent};
use sagittarius_testkit::TestNetwork;
use sagittarius_testkit::mocks::JournalFault;
use sagittarius_types::{IntentId, ParentCertificate, Round, SignatureBytes, ValidatedBlock};

const VIEWS: u64 = 8;

#[derive(Clone, Debug)]
enum Op {
    Vote(u64, usize),
    Timeout(u64),
    Propose(u64, usize),
    Persist(u8),
    Sign,
    Deliver,
    DeliverStale(usize),
    Halt,
    Crash,
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        6 => (1..=VIEWS, 0usize..4).prop_map(|(v, k)| Op::Vote(v, k)),
        2 => (1..=VIEWS).prop_map(Op::Timeout),
        2 => (1..=VIEWS, 0usize..3).prop_map(|(v, k)| Op::Propose(v, k)),
        8 => prop_oneof![8 => Just(0u8), 1 => Just(1u8), 1 => Just(2u8)].prop_map(Op::Persist),
        6 => Just(Op::Sign),
        5 => Just(Op::Deliver),
        1 => any::<usize>().prop_map(Op::DeliverStale),
        1 => Just(Op::Halt),
        2 => Just(Op::Crash),
    ]
}

/// Per view, competing blocks of different justify ranks: the chain block
/// (justify `v - 1`), a block justified by genesis, one justified by
/// `v - 2`, and from view 4 one on a fork: justified by the certificate of a
/// view `v - 1` block that branches off the chain at `v - 3`, so its lock
/// does not extend the main chain's.
fn pool(blocks: &Blocks<'_>) -> Vec<Vec<ValidatedBlock>> {
    (1..=VIEWS)
        .map(|v| {
            let tag = u8::try_from(v).unwrap();
            let mut options = vec![blocks.at(v).clone(), blocks.child(0, v, 100 + tag)];
            if v >= 3 {
                options.push(blocks.child(v - 2, v, 200 + tag));
            }
            if v >= 4 {
                let fork = blocks.child(v - 3, v - 1, 50 + tag);
                let qc = ParentCertificate::Quorum(blocks.net.full_qc(fork.round(), fork.id()));
                options.push(blocks.child_of(&fork.as_parent(), qc, v, 60 + tag));
            }
            options
        })
        .collect()
}

#[derive(Default)]
struct Runtime {
    to_persist: VecDeque<SafetyIntent>,
    to_sign: VecDeque<DurableIntent>,
    to_deliver: VecDeque<(IntentId, SignatureBytes)>,
    /// Completions from before a crash, which may still arrive afterwards.
    stale: Vec<(IntentId, SignatureBytes)>,
}

#[derive(Default, Debug)]
struct Coverage {
    crashes: usize,
    resumes: usize,
    released: usize,
    already_voted: usize,
    below_lock: usize,
    failed: usize,
    halted: usize,
    /// Votes authorized for a block justified by a fork's certificate.
    fork_votes: usize,
}

fn monotone(node: &Node<'_>) -> (Round, Round, Round) {
    let s = node.rules.durable();
    (
        s.last_voted_view(),
        s.last_proposed_view(),
        s.locked_qc().view(),
    )
}

/// Applies one operation; returns the refusal, if the op was refused.
fn step(
    node: &mut Node<'_>,
    rt: &mut Runtime,
    pool: &[Vec<ValidatedBlock>],
    op: &Op,
    coverage: &mut Coverage,
) -> Result<Option<Refusal>, TestCaseError> {
    Ok(match op {
        Op::Vote(v, k) => {
            let options = &pool[usize::try_from(v - 1).unwrap()];
            let index = k % options.len();
            let result = node.rules.authorize_vote(&options[index], r(*v));
            if result.is_ok() && index == 3 {
                coverage.fork_votes += 1;
            }
            result.map(|i| rt.to_persist.push_back(i)).err()
        }
        Op::Timeout(v) => node
            .rules
            .authorize_timeout(r(*v))
            .map(|i| rt.to_persist.push_back(i))
            .err(),
        Op::Propose(v, k) => {
            let options = &pool[usize::try_from(v - 1).unwrap()];
            node.rules
                .authorize_proposal(&options[k % options.len()])
                .map(|i| rt.to_persist.push_back(i))
                .err()
        }
        Op::Halt => {
            let a = &pool[0][0];
            let b = &pool[0][1];
            let evidence = HaltEvidence::conflicting_commit(a.height(), a.id(), b.id()).unwrap();
            node.rules
                .halt(evidence)
                .map(|i| rt.to_persist.push_back(i))
                .err()
        }
        Op::Persist(fault) => {
            if let Some(intent) = rt.to_persist.pop_front() {
                let fault = match fault {
                    1 => JournalFault::BeforeWrite,
                    2 => JournalFault::AfterWrite,
                    _ => JournalFault::None,
                };
                if let Ok(Some(durable)) = node.persist_with(&intent, fault) {
                    rt.to_sign.push_back(durable);
                }
            }
            None
        }
        Op::Sign => {
            if let Some(durable) = rt.to_sign.pop_front() {
                // `Node::sign` asserts the statement has a durable record.
                let signature = node.sign(&durable);
                rt.to_deliver.push_back((durable.id(), signature));
            }
            None
        }
        Op::Deliver => {
            if let Some((id, signature)) = rt.to_deliver.pop_front()
                && let Ok(signed) = node.deliver(id, signature)
            {
                coverage.released += 1;
                node.sent.push(signed);
            }
            None
        }
        Op::DeliverStale(i) => {
            if !rt.stale.is_empty() {
                let (id, signature) = rt.stale[i % rt.stale.len()];
                if let Ok(signed) = node.deliver(id, signature) {
                    // Only possible for the very statement now durable.
                    prop_assert!(
                        node.signed_ever
                            .iter()
                            .any(|(a, _)| a == signed.authorization())
                    );
                }
            }
            None
        }
        Op::Crash => {
            rt.stale.extend(rt.to_deliver.drain(..));
            rt.to_persist.clear();
            rt.to_sign.clear();
            coverage.crashes += 1;
            if let Some(resume) = node.crash() {
                coverage.resumes += 1;
                rt.to_sign.push_back(resume);
            }
            None
        }
    })
}

fn run(
    net: &TestNetwork,
    pool: &[Vec<ValidatedBlock>],
    me: usize,
    ops: &[Op],
    coverage: &mut Coverage,
) -> Result<(), TestCaseError> {
    let mut node = Node::new(net, me);
    let mut rt = Runtime::default();
    let mut floor = monotone(&node);
    for op in ops {
        let refusal = step(&mut node, &mut rt, pool, op, coverage)?;
        match refusal {
            Some(Refusal::AlreadyVoted { .. }) => coverage.already_voted += 1,
            Some(Refusal::BelowLock { .. }) => coverage.below_lock += 1,
            Some(Refusal::Failed) => coverage.failed += 1,
            Some(Refusal::Halted) => coverage.halted += 1,
            _ => {}
        }
        // Acknowledged state never goes backwards, across crashes included.
        let now = monotone(&node);
        prop_assert!(now.0 >= floor.0 && now.1 >= floor.1 && now.2 >= floor.2);
        floor = now;
    }
    node.assert_no_conflicting_signatures();

    // In journal order, each vote is in a view above everything voted or
    // timed out in earlier records: one vote per view, never after a timeout.
    let records = decoded(&node.journal);
    for pair in records.windows(2) {
        let (before, after) = (&pair[0].1, &pair[1].1);
        if let Authorization::Vote(s) = after.authorization {
            prop_assert!(s.view > before.last_voted_view);
        }
        if let Authorization::Proposal(s) = after.authorization {
            prop_assert!(s.round > before.last_proposed_view);
        }
    }
    Ok(())
}

#[test]
fn crashes_and_reordering_never_produce_conflicting_signatures() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let blocks = Blocks::new(&net, VIEWS);
    let pool = pool(&blocks);
    let coverage = RefCell::new(Coverage::default());
    let strategy = (0usize..4, proptest::collection::vec(op(), 0..60));
    TestRunner::new(Config::with_cases(256))
        .run(&strategy, |(me, ops)| {
            run(&net, &pool, me, &ops, &mut coverage.borrow_mut())
        })
        .unwrap();
    let c = coverage.into_inner();
    assert!(
        c.crashes > 0
            && c.resumes > 0
            && c.released > 0
            && c.already_voted > 0
            && c.below_lock > 0
            && c.failed > 0
            && c.halted > 0
            && c.fork_votes > 0,
        "generated runs missed a case: {c:?}"
    );
}
