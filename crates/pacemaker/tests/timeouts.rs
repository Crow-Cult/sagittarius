//! Timeouts and timeout certificates (O1, O2, T2) and halting (H1).

mod common;

use common::{Evidence, Node, entered, r, round_robin};
use sagittarius_pacemaker::{Action, StopReason, TimerKind};
use sagittarius_testkit::TestNetwork;

fn sends(actions: &[Action]) -> Vec<u64> {
    actions
        .iter()
        .filter_map(|a| match a {
            Action::SendTimeout { view } => Some(view.get()),
            _ => None,
        })
        .collect()
}

fn broadcast_tcs(actions: &[Action]) -> Vec<sagittarius_types::VerifiedTc> {
    actions
        .iter()
        .filter_map(|a| match a {
            Action::BroadcastTc(tc) => Some(tc.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn own_timeout_on_view_timer_expiry() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let ev = Evidence::new(&net);
    let mut node = Node::new(&ev, 0, round_robin(&net));
    node.start();
    assert_eq!(sends(&node.advance(999)), Vec::<u64>::new());
    let out = node.advance(1);
    assert_eq!(sends(&out), vec![1]);
    assert!(node.timer(TimerKind::Retransmit(r(1))).is_some());
}

#[test]
fn join_at_weak_quorum_and_form_tc_at_quorum() {
    // W = 4: weak quorum 2, quorum 3.
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let ev = Evidence::new(&net);
    let mut node = Node::new(&ev, 0, round_robin(&net));
    node.start();

    assert_eq!(node.timeout(1, 1), vec![]);
    assert_eq!(node.timeout(1, 1), vec![], "a duplicate sender counts once");
    let out = node.timeout(2, 1);
    assert_eq!(sends(&out), vec![1], "weak quorum: join with own timeout");
    assert!(broadcast_tcs(&out).is_empty());

    // Consensus signs the own timeout and loops it back; it completes TC_1.
    let out = node.timeout(0, 1);
    let tcs = broadcast_tcs(&out);
    let expected = ev.certs.verify_tc(&net.tc(r(1), [0, 1, 2])).unwrap();
    assert_eq!(tcs, vec![expected]);
    assert_eq!(entered(&out), vec![r(2)]);
    assert_eq!(
        sends(&out),
        Vec::<u64>::new(),
        "already timed out in view 1"
    );

    // The TC is broadcast once: later timeouts and the TC itself are stale now.
    assert_eq!(node.timeout(3, 1), vec![]);
    assert_eq!(node.tc(1), vec![]);
}

/// Timeouts for different views never add up (verification review,
/// 2026-11-10): three senders in views 1, 2 and 3, three of four by count,
/// neither join nor form a certificate; the same senders in one view do.
#[test]
fn timeouts_for_different_views_never_add_up() {
    // W = 4: weak quorum 2, quorum 3.
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let ev = Evidence::new(&net);
    let mut node = Node::new(&ev, 0, round_robin(&net));
    node.start();
    for (sender, view) in [(1, 1), (2, 2), (3, 3)] {
        let out = node.timeout(sender, view);
        assert!(
            sends(&out).is_empty(),
            "no join from {sender} in view {view}"
        );
        assert!(broadcast_tcs(&out).is_empty());
    }
    assert_eq!(node.pm.current_view(), r(1));

    // Sender 2 in view 1 as well: weak quorum there, so join it.
    assert_eq!(sends(&node.timeout(2, 1)), vec![1]);
    // The own timeout completes view 1's certificate, of view-1 timeouts only.
    let out = node.timeout(0, 1);
    let tcs = broadcast_tcs(&out);
    assert_eq!(tcs.len(), 1);
    assert_eq!(tcs[0].view(), r(1));
    assert_eq!(
        tcs[0].tc().signers.iter().collect::<Vec<_>>(),
        vec![0, 1, 2]
    );
    assert_eq!(entered(&out), vec![r(2)]);
}

#[test]
fn view_timer_after_joining_does_not_sign_again() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let ev = Evidence::new(&net);
    let mut node = Node::new(&ev, 0, round_robin(&net));
    node.start();
    node.timeout(1, 1);
    assert_eq!(sends(&node.timeout(2, 1)), vec![1]);
    let out = node.advance(1000);
    assert_eq!(sends(&out), Vec::<u64>::new());
    assert!(out.contains(&Action::RetransmitTimeout { view: r(1) }));
}

#[test]
fn weak_quorum_and_quorum_are_measured_in_power_not_count() {
    let net = TestNetwork::new(&[1, 2, 3, 4]); // W = 10: weak 4, quorum 7
    let ev = Evidence::new(&net);
    let by_power = |p: u64| (0..net.len()).find(|&i| net.power(i) == p).unwrap();
    let (one, two, three, four) = (by_power(1), by_power(2), by_power(3), by_power(4));
    let mut node = Node::new(&ev, one, round_robin(&net));
    node.start();

    // Two light validators (power 3) are below weak quorum.
    assert_eq!(node.timeout(two, 1), vec![]);
    let mut light = Node::new(&ev, one, round_robin(&net));
    light.start();
    light.timeout(two, 1);
    assert_eq!(sends(&light.timeout(one, 1)), Vec::<u64>::new());

    // One heavy validator alone reaches weak quorum.
    let mut heavy = Node::new(&ev, one, round_robin(&net));
    heavy.start();
    assert_eq!(sends(&heavy.timeout(four, 1)), vec![1]);

    // 2 + 4 = 6 < 7; adding power 3 forms the TC although 3 of 4 signed.
    node.timeout(four, 1);
    assert!(broadcast_tcs(&node.timeout(four, 1)).is_empty());
    let out = node.timeout(three, 1);
    assert_eq!(broadcast_tcs(&out).len(), 1);
    assert_eq!(broadcast_tcs(&out)[0].power(), 9);
    assert_eq!(entered(&out), vec![r(2)]);
}

#[test]
fn timeouts_for_a_future_view_can_form_its_tc() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let ev = Evidence::new(&net);
    let mut node = Node::new(&ev, 0, round_robin(&net));
    node.start();
    node.timeout(1, 5);
    let out = node.timeout(2, 5);
    assert_eq!(sends(&out), vec![5], "join a future view at weak quorum");
    assert_eq!(node.pm.current_view(), r(1));
    let out = node.timeout(0, 5);
    assert_eq!(entered(&out), vec![r(6)]);
    assert_eq!(broadcast_tcs(&out)[0].view(), r(5));
}

#[test]
fn joined_future_view_retransmits_once_entered() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let ev = Evidence::new(&net);
    let mut node = Node::new(&ev, 0, round_robin(&net));
    node.start();
    node.timeout(1, 3);
    assert_eq!(sends(&node.timeout(2, 3)), vec![3]);
    assert!(node.timer(TimerKind::Retransmit(r(3))).is_none());
    node.tc(2);
    assert_eq!(node.pm.current_view(), r(3));
    assert!(node.timer(TimerKind::Retransmit(r(3))).is_some());
    // The view timer then fires without a second signature.
    assert_eq!(sends(&node.advance(60_000)), Vec::<u64>::new());
}

#[test]
fn timeouts_below_the_current_view_are_ignored() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let ev = Evidence::new(&net);
    let mut node = Node::new(&ev, 0, round_robin(&net));
    node.start();
    node.qc(2);
    for i in 0..4 {
        assert_eq!(node.timeout(i, 2), vec![]);
    }
    assert_eq!(node.pm.buffered_timeouts(), 0);
}

#[test]
fn a_sender_flooding_future_views_holds_one_buffer_slot() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let ev = Evidence::new(&net);
    let mut node = Node::new(&ev, 0, round_robin(&net));
    node.start();
    for view in 10..200 {
        assert_eq!(node.timeout(1, view), vec![]);
    }
    assert_eq!(node.pm.buffered_timeouts(), 1);
    // A lower view after a higher one is not counted.
    assert_eq!(node.timeout(1, 50), vec![]);
    assert_eq!(node.pm.buffered_timeouts(), 1);

    // The kept timeout is the highest and still counts toward its view.
    assert_eq!(sends(&node.timeout(2, 199)), vec![199]);
    let out = node.timeout(0, 199);
    assert_eq!(entered(&out), vec![r(200)]);
    assert_eq!(node.pm.buffered_timeouts(), 0);
}

#[test]
fn current_view_timeouts_survive_a_senders_future_timeout() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let ev = Evidence::new(&net);
    let mut node = Node::new(&ev, 0, round_robin(&net));
    node.start();
    node.timeout(1, 1);
    node.timeout(1, 9); // sender 1 moves on; its view-1 timeout still counts
    assert_eq!(node.pm.buffered_timeouts(), 2);
    assert_eq!(sends(&node.timeout(2, 1)), vec![1]);
    assert_eq!(entered(&node.timeout(0, 1)), vec![r(2)]);
}

#[test]
fn halt_cancels_timers_and_ignores_every_later_input() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let ev = Evidence::new(&net);
    let mut node = Node::new(&ev, 3, round_robin(&net));
    node.start();
    node.tc(1);
    node.tc(2); // leader of view 3, waiting: view timer plus ladder
    let live: Vec<_> = node.pm.timers().map(|(id, _)| id).collect();
    assert!(live.len() >= 2);

    let out = node.pm.halt();
    let mut expected: Vec<Action> = live.iter().map(|&id| Action::CancelTimer(id)).collect();
    expected.push(Action::Stopped(StopReason::Halted));
    assert_eq!(out, expected);
    assert_eq!(node.pm.stopped(), Some(StopReason::Halted));

    assert_eq!(node.qc(2), vec![]);
    assert_eq!(node.tc(3), vec![]);
    for i in 0..4 {
        assert_eq!(node.timeout(i, 3), vec![]);
    }
    for id in live {
        assert_eq!(node.pm.on_timer(id), vec![]);
    }
    assert_eq!(node.pm.halt(), vec![]);
    assert_eq!(node.pm.current_view(), r(3));
}
