//! "HotStuff-2 view change" row of the verification matrix: view entry (E1)
//! and the leader wait (P1, P1a, P1b), timed on a virtual clock.

mod common;

use common::{Evidence, Node, entered, proposals, r, round_robin};
use sagittarius_pacemaker::{Action, Entry, TimerKind};
use sagittarius_testkit::TestNetwork;

/// Four equal validators; round-robin leaders, so index 3 leads views 3, 7, ...
fn equal() -> TestNetwork {
    TestNetwork::new(&[1, 1, 1, 1])
}

/// Drives `node` from view 1 to view `view` by timeout certificates only, so
/// `high_qc` stays at genesis. Returns the actions of the last entry.
fn enter_by_tcs<L: Fn(sagittarius_types::Round) -> sagittarius_types::ValidatorId>(
    node: &mut Node<'_, L>,
    view: u64,
) -> Vec<Action> {
    node.start();
    let mut last = Vec::new();
    for w in 1..view {
        last = node.tc(w);
    }
    last
}

#[test]
fn leader_entering_by_qc_proposes_at_once_without_entry_tc() {
    let net = equal();
    let ev = Evidence::new(&net);
    let mut node = Node::new(&ev, 1, round_robin(&net));
    let out = node.start();
    assert_eq!(entered(&out), vec![r(1)]);
    assert_eq!(proposals(&out), vec![(r(1), None)]);
    assert!(!out.iter().any(|a| matches!(a, Action::SendNewView { .. })));

    let out = node.qc(4);
    assert_eq!(entered(&out), vec![r(5)]);
    assert_eq!(proposals(&out), vec![(r(5), None)]);
}

#[test]
fn stake_weighted_schedule_is_supplied_by_the_runtime() {
    let net = TestNetwork::new(&[1, 2, 3, 4]);
    let ev = Evidence::new(&net);
    let leader = net.leader_index(r(1));
    let schedule = |v| net.id(net.leader_index(v));
    let mut node = Node::new(&ev, leader, schedule);
    assert_eq!(proposals(&node.start()), vec![(r(1), None)]);
    let other = (leader + 1) % net.len();
    let mut node = Node::new(&ev, other, schedule);
    assert_eq!(proposals(&node.start()), vec![]);
}

#[test]
fn leader_entering_by_tc_waits_max_of_two_delta_and_a_third_of_the_timer() {
    let net = equal();
    let ev = Evidence::new(&net);
    let mut node = Node::new(&ev, 3, round_robin(&net));
    let out = enter_by_tcs(&mut node, 3);
    let entry_time = node.now;
    // k = 3 - 0 - 1 = 2: d_2 = 2250 ms, wait = max(500, 750) = 750 ms.
    assert_eq!(node.pm.view_timer_ms(), 2250);
    assert_eq!(proposals(&out), vec![]);
    assert!(out.contains(&Action::EnteredView {
        view: r(3),
        entry: Entry::Tc
    }));

    assert_eq!(proposals(&node.advance(749)), vec![]);
    let out = node.advance(1);
    assert_eq!(proposals(&out), vec![(r(3), Some(r(2)))]);
    assert_eq!(node.now - entry_time, 750);
    // Proposing cleared the ladder; only the view timer is left.
    assert_eq!(
        node.pm.timers().map(|(_, k)| k).collect::<Vec<_>>(),
        vec![TimerKind::View(r(3))]
    );
}

#[test]
fn long_backoff_lengthens_the_wait_to_a_third_of_the_timer() {
    let net = equal();
    let ev = Evidence::new(&net);
    let mut node = Node::new(&ev, 3, round_robin(&net));
    enter_by_tcs(&mut node, 7);
    // k = 6: d_6 = 11389 ms, wait = 3796 ms.
    assert_eq!(node.pm.view_timer_ms(), 11_389);
    assert_eq!(proposals(&node.advance(3795)), vec![]);
    assert_eq!(proposals(&node.advance(1)), vec![(r(7), Some(r(6)))]);
}

#[test]
fn new_view_raising_high_qc_moves_the_deadline_earlier() {
    let net = equal();
    let ev = Evidence::new(&net);

    // QC_1 arrives 300 ms after entry: k drops to 1, wait to 500 ms.
    let mut node = Node::new(&ev, 3, round_robin(&net));
    enter_by_tcs(&mut node, 3);
    let entry_time = node.now;
    node.advance(300);
    let out = node.qc(1);
    assert_eq!(proposals(&out), vec![]);
    assert_eq!(node.pm.high_qc_view(), r(1));
    // The 750 ms rung is no longer needed.
    assert!(out.iter().any(|a| matches!(a, Action::CancelTimer(_))));
    assert_eq!(proposals(&node.advance(199)), vec![]);
    assert_eq!(proposals(&node.advance(1)), vec![(r(3), Some(r(2)))]);
    assert_eq!(node.now - entry_time, 500);

    // QC_1 arrives 600 ms after entry: the new deadline has passed.
    let mut node = Node::new(&ev, 3, round_robin(&net));
    enter_by_tcs(&mut node, 3);
    node.advance(600);
    assert_eq!(proposals(&node.qc(1)), vec![(r(3), Some(r(2)))]);
}

#[test]
fn previous_view_qc_ends_the_wait_at_once_and_drops_the_entry_tc() {
    let net = equal();
    let ev = Evidence::new(&net);
    let mut node = Node::new(&ev, 3, round_robin(&net));
    enter_by_tcs(&mut node, 3);
    node.advance(10);
    let out = node.qc(2);
    assert_eq!(entered(&out), vec![], "QC_2 does not re-enter view 3");
    assert_eq!(proposals(&out), vec![(r(3), None)]);
}

#[test]
fn certificate_revealed_after_the_proposal_does_not_repropose() {
    // A Byzantine aggregator withholds QC_2 and reveals it after the wait. It
    // raises high_qc (the lock is the safety crate's, E2.2) but cannot cause a
    // second proposal in the view.
    let net = equal();
    let ev = Evidence::new(&net);
    let mut node = Node::new(&ev, 3, round_robin(&net));
    enter_by_tcs(&mut node, 3);
    assert_eq!(proposals(&node.advance(750)).len(), 1);
    let out = node.qc(2);
    assert_eq!(proposals(&out), vec![]);
    assert_eq!(node.pm.high_qc_view(), r(2));
    assert_eq!(node.pm.current_view(), r(3));
    assert_eq!(proposals(&node.advance(60_000)), vec![]);
}

#[test]
fn non_leader_sends_new_view_only_after_a_tc() {
    let net = equal();
    let ev = Evidence::new(&net);
    let mut node = Node::new(&ev, 0, round_robin(&net));
    let out = node.start();
    assert!(!out.iter().any(|a| matches!(a, Action::SendNewView { .. })));

    let out = node.tc(1);
    assert!(out.contains(&Action::SendNewView {
        view: r(2),
        leader: net.id(2)
    }));
    let out = node.qc(2);
    assert_eq!(entered(&out), vec![r(3)]);
    assert!(!out.iter().any(|a| matches!(a, Action::SendNewView { .. })));
}

#[test]
fn leader_does_not_send_new_view_to_itself() {
    let net = equal();
    let ev = Evidence::new(&net);
    let mut node = Node::new(&ev, 2, round_robin(&net));
    node.start();
    let out = node.tc(1);
    assert_eq!(entered(&out), vec![r(2)]);
    assert!(!out.iter().any(|a| matches!(a, Action::SendNewView { .. })));
}

#[test]
fn view_entry_actions_come_in_protocol_order() {
    let net = equal();
    let ev = Evidence::new(&net);
    let mut node = Node::new(&ev, 0, round_robin(&net));
    node.start();
    let tc = ev.tc(1);
    let out = node.tc(1);
    let names: Vec<&str> = out
        .iter()
        .map(|a| match a {
            Action::BroadcastTc(_) => "broadcast_tc",
            Action::CancelTimer(_) => "cancel",
            Action::EnteredView { .. } => "entered",
            Action::ArmTimer { .. } => "arm",
            Action::SendNewView { .. } => "new_view",
            _ => "other",
        })
        .collect();
    assert_eq!(
        names,
        vec!["broadcast_tc", "cancel", "entered", "arm", "new_view"]
    );
    assert_eq!(out[0], Action::BroadcastTc(tc));
    assert_eq!(
        node.pm.entry_tc().map(sagittarius_types::VerifiedTc::view),
        Some(r(1))
    );
}
