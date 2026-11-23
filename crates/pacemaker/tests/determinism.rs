//! Generated input sequences: identical inputs give identical actions, and
//! protocol invariants hold after every input.

mod common;

use std::cell::RefCell;
use std::collections::BTreeSet;

use common::{Evidence, r, round_robin};
use proptest::prelude::*;
use proptest::test_runner::{Config, TestRunner};
use sagittarius_pacemaker::{Action, Entry, Env, Pacemaker, PacemakerConfig, TimerKind};
use sagittarius_testkit::TestNetwork;
use sagittarius_types::{Round, TimerId, VerifiedParent, VerifiedTc, VerifiedTimeout};

const VIEWS: u64 = 10;

#[derive(Clone, Debug)]
enum Op {
    Qc(u64),
    Tc(u64),
    Timeout(usize, u64),
    /// Fire the live timer at this position (mod the live count).
    FireLive(usize),
    /// Fire an arbitrary, possibly stale or never-armed, timer ID.
    FireAny(u64),
    Halt,
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        3 => (0..VIEWS).prop_map(Op::Qc),
        3 => (1..VIEWS).prop_map(Op::Tc),
        6 => (0usize..4, 1..VIEWS).prop_map(|(i, v)| Op::Timeout(i, v)),
        6 => any::<usize>().prop_map(Op::FireLive),
        1 => (0u64..64).prop_map(Op::FireAny),
        1 => Just(Op::Halt),
    ]
}

struct Pools {
    qcs: Vec<VerifiedParent>,
    tcs: Vec<VerifiedTc>,
    timeouts: Vec<Vec<VerifiedTimeout>>,
}

/// One input's actions, with the timer ID it fired, if any.
type Step = (Option<TimerId>, Vec<Action>);

fn run(pools: &Pools, ev: &Evidence<'_>, me: usize, ops: &[Op]) -> Vec<Step> {
    let net = ev.net;
    let leaders = round_robin(net);
    let env = Env {
        leaders: &leaders,
        certs: &ev.certs,
    };
    let mut pm = Pacemaker::new(PacemakerConfig::new(*net.genesis().timing(), net.id(me)).unwrap());
    let mut steps = vec![(None, pm.start(&pools.qcs[0], &env))];
    for op in ops {
        let mut fired = None;
        let out = match op {
            Op::Qc(v) => pm.on_qc(&pools.qcs[usize::try_from(*v).unwrap()], &env),
            Op::Tc(v) => pm.on_tc(&pools.tcs[usize::try_from(*v).unwrap()], &env),
            Op::Timeout(i, v) => {
                pm.on_timeout(&pools.timeouts[*i][usize::try_from(*v).unwrap()], &env)
            }
            Op::FireLive(n) => {
                let live: Vec<TimerId> = pm.timers().map(|(id, _)| id).collect();
                if live.is_empty() {
                    Vec::new()
                } else {
                    fired = Some(live[n % live.len()]);
                    pm.on_timer(live[n % live.len()])
                }
            }
            Op::FireAny(id) => {
                fired = Some(TimerId::new(*id));
                pm.on_timer(TimerId::new(*id))
            }
            Op::Halt => pm.halt(),
        };
        steps.push((fired, out));
    }
    steps
}

/// Checks the invariants over one run, replaying the pacemaker's observable
/// state from its actions.
fn check(net: &TestNetwork, me: usize, run: &[Step]) -> Result<(), TestCaseError> {
    let leaders = round_robin(net);
    let mut view = Round::ZERO;
    let mut live: BTreeSet<TimerId> = BTreeSet::new();
    let mut last_id: Option<TimerId> = None;
    let mut proposed = BTreeSet::new();
    let mut timed_out = BTreeSet::new();
    let mut stopped = false;
    for (fired, step) in run {
        let fired_live = fired.is_some_and(|id| live.remove(&id));
        if fired.is_some() && !fired_live {
            prop_assert!(step.is_empty(), "stale expiry had an effect: {step:?}");
        }
        if stopped {
            prop_assert!(step.is_empty(), "input accepted after stopping: {step:?}");
        }
        let mut tc_in_step: Option<Round> = None;
        for action in step {
            match action {
                Action::ArmTimer { id, kind, .. } => {
                    prop_assert!(last_id.is_none_or(|last| *id > last), "timer ID reused");
                    last_id = Some(*id);
                    live.insert(*id);
                    let timer_view = match kind {
                        TimerKind::View(v) | TimerKind::Retransmit(v) | TimerKind::Backup(v) => *v,
                        TimerKind::LeaderWait { view, .. } => *view,
                    };
                    prop_assert_eq!(
                        timer_view,
                        view,
                        "timer for a view other than the current one"
                    );
                }
                Action::CancelTimer(id) => prop_assert!(live.remove(id), "cancel of a dead timer"),
                Action::BroadcastTc(tc) => tc_in_step = Some(tc.view()),
                Action::EnteredView {
                    view: new_view,
                    entry,
                } => {
                    prop_assert!(*new_view > view, "view did not increase");
                    prop_assert!(live.is_empty(), "old timers survive view entry");
                    if *entry == Entry::Tc {
                        prop_assert_eq!(tc_in_step.and_then(Round::checked_next), Some(*new_view));
                    }
                    view = *new_view;
                }
                Action::Propose { view: v, entry_tc } => {
                    prop_assert_eq!(*v, view);
                    prop_assert_eq!(leaders(*v), net.id(me), "proposal by a non-leader");
                    prop_assert!(proposed.insert(*v), "two proposals in one view");
                    if let Some(tc) = entry_tc {
                        prop_assert_eq!(tc.view().checked_next(), Some(*v));
                    }
                }
                Action::ProposeAsBackup { view: v } => {
                    prop_assert_eq!(*v, view);
                    prop_assert!(proposed.insert(*v), "two proposals in one view");
                }
                Action::SendTimeout { view: v } => {
                    prop_assert!(*v >= view);
                    prop_assert!(timed_out.insert(*v), "two timeouts signed for one view");
                }
                Action::RetransmitTimeout { view: v } => {
                    prop_assert!(timed_out.contains(v), "retransmitting an unsigned timeout");
                }
                Action::SendNewView { view: v, leader } => {
                    prop_assert_eq!(*leader, leaders(*v));
                    prop_assert!(*leader != net.id(me));
                }
                Action::Stopped(_) => {
                    prop_assert!(live.is_empty());
                    stopped = true;
                }
            }
        }
        // View timer, retransmission, and at most two ladder rungs for the
        // default timing at these views.
        prop_assert!(live.len() <= 2 + 9);
    }
    Ok(())
}

#[test]
fn generated_inputs_are_deterministic_and_keep_the_invariants() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let ev = Evidence::new(&net);
    let pools = Pools {
        qcs: (0..VIEWS)
            .map(|v| if v == 0 { ev.genesis() } else { ev.qc(v) })
            .collect(),
        tcs: (0..VIEWS).map(|v| ev.tc(v.max(1))).collect(),
        timeouts: (0..4)
            .map(|i| (0..VIEWS).map(|v| ev.timeout(i, v.max(1))).collect())
            .collect(),
    };
    let strategy = (0usize..4, proptest::collection::vec(op(), 0..80));
    let mut runner = TestRunner::new(Config::with_cases(512));
    // Counts of interesting actions across all cases, so the invariants are
    // not passing vacuously.
    let seen = RefCell::new([0usize; 5]);
    runner
        .run(&strategy, |(me, ops)| {
            let first = run(&pools, &ev, me, &ops);
            let second = run(&pools, &ev, me, &ops);
            prop_assert_eq!(&first, &second);
            check(&net, me, &first)?;
            let mut seen = seen.borrow_mut();
            for action in first.iter().flat_map(|(_, step)| step) {
                match action {
                    Action::Propose { entry_tc: None, .. } => seen[0] += 1,
                    Action::Propose {
                        entry_tc: Some(_), ..
                    } => seen[1] += 1,
                    Action::BroadcastTc(tc) if tc.power() < 4 => seen[2] += 1,
                    Action::RetransmitTimeout { .. } => seen[3] += 1,
                    Action::Stopped(_) => seen[4] += 1,
                    _ => {}
                }
            }
            Ok(())
        })
        .unwrap();
    let seen = seen.into_inner();
    assert!(
        seen.iter().all(|&n| n > 0),
        "uncovered action kinds: {seen:?}"
    );
    assert_eq!(pools.qcs[1].view(), r(1));
}
