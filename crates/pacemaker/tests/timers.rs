//! "Rounds/timers" row of the verification matrix.

mod common;

use common::{Evidence, Node, armed, entered, r, round_robin};
use sagittarius_pacemaker::{Action, PacemakerConfig, TimerKind};
use sagittarius_testkit::TestNetwork;
use sagittarius_types::{ParentCertificate, TimerId, Timing};

fn equal() -> TestNetwork {
    TestNetwork::new(&[1, 1, 1, 1])
}

fn view_timers(actions: &[Action]) -> Vec<(u64, u64)> {
    armed(actions)
        .into_iter()
        .filter_map(|(kind, ms)| match kind {
            TimerKind::View(v) => Some((v.get(), ms)),
            _ => None,
        })
        .collect()
}

#[test]
fn timer_grows_by_half_per_failed_view_and_resets_after_a_qc() {
    let net = equal();
    let ev = Evidence::new(&net);
    let mut node = Node::new(&ev, 0, round_robin(&net));
    let mut timers = view_timers(&node.start());
    for w in 1..=10 {
        timers.extend(view_timers(&node.tc(w)));
    }
    assert_eq!(
        timers,
        vec![
            (1, 1000),
            (2, 1500),
            (3, 2250),
            (4, 3375),
            (5, 5062),
            (6, 7593),
            (7, 11_389),
            (8, 17_083),
            (9, 25_624),
            (10, 30_000),
            (11, 30_000),
        ]
    );
    // Entering by QC_11 resets k to 0.
    assert_eq!(view_timers(&node.qc(11)), vec![(12, 1000)]);
}

#[test]
fn an_older_qc_shortens_the_next_view_timer_not_the_current_one() {
    let net = equal();
    let ev = Evidence::new(&net);
    let mut node = Node::new(&ev, 0, round_robin(&net));
    node.start();
    for w in 1..4 {
        node.tc(w);
    }
    assert_eq!(node.pm.view_timer_ms(), 3375); // view 4, k = 3
    let out = node.qc(2);
    assert_eq!(entered(&out), vec![]);
    assert_eq!(view_timers(&out), vec![]);
    assert_eq!(node.pm.view_timer_ms(), 3375);
    // View 5 entered with high_qc at view 2: k = 2.
    assert_eq!(view_timers(&node.tc(4)), vec![(5, 2250)]);
}

#[test]
fn huge_backoff_saturates_at_the_cap() {
    let net = equal();
    let ev = Evidence::new(&net);
    let mut node = Node::new(&ev, 0, round_robin(&net));
    node.start();
    assert_eq!(
        view_timers(&node.tc(1 << 40)),
        vec![((1 << 40) + 1, 30_000)]
    );
}

#[test]
fn views_move_forward_only_on_previous_view_evidence() {
    let net = equal();
    let ev = Evidence::new(&net);
    let mut node = Node::new(&ev, 0, round_robin(&net));
    assert_eq!(node.pm.current_view(), r(0));
    node.start();
    assert_eq!(node.pm.current_view(), r(1));

    assert_eq!(entered(&node.qc(5)), vec![r(6)]);
    // Older or current-view-minus-one evidence never moves the view back or sideways.
    for out in [node.qc(3), node.qc(5), node.tc(4), node.tc(5)] {
        assert_eq!(entered(&out), vec![]);
        assert!(!out.iter().any(|a| matches!(a, Action::BroadcastTc(_))));
    }
    assert_eq!(node.pm.high_qc_view(), r(5));
    assert_eq!(entered(&node.tc(6)), vec![r(7)]);
    // A TC for a later view jumps ahead; the view is always evidence + 1.
    assert_eq!(entered(&node.tc(20)), vec![r(21)]);
    assert_eq!(node.pm.current_view(), r(21));
}

#[test]
fn evidence_from_another_chain_cannot_advance_the_view() {
    let net = equal();
    let ev = Evidence::new(&net);
    let foreign_net = TestNetwork::new(&[1, 1, 1, 2]);
    let foreign = Evidence::new(&foreign_net);
    assert_ne!(net.context(), foreign_net.context());

    let mut node = Node::new(&ev, 0, round_robin(&net));
    node.start();
    let qc = foreign.qc(5);
    let tc = foreign.tc(5);
    let timeout = foreign.timeout(0, 1);
    assert_eq!(node.with_env(|pm, env| pm.on_qc(&qc, env)), vec![]);
    assert_eq!(node.with_env(|pm, env| pm.on_tc(&tc, env)), vec![]);
    assert_eq!(
        node.with_env(|pm, env| pm.on_timeout(&timeout, env)),
        vec![]
    );
    assert_eq!(node.pm.current_view(), r(1));
    assert_eq!(node.pm.high_qc_view(), r(0));
    assert_eq!(node.pm.buffered_timeouts(), 0);
}

#[test]
fn view_counter_exhaustion_stops_entry_without_wrapping() {
    let net = equal();
    let ev = Evidence::new(&net);
    let mut node = Node::new(&ev, 0, round_robin(&net));
    node.start();
    let out = node.qc(u64::MAX);
    assert_eq!(entered(&out), vec![]);
    assert_eq!(node.pm.high_qc_view(), r(u64::MAX));
    assert_eq!(node.pm.current_view(), r(1));

    assert_eq!(entered(&node.tc(u64::MAX - 1)), vec![r(u64::MAX)]);
    assert_eq!(node.tc(u64::MAX), vec![]);
    assert_eq!(node.pm.current_view(), r(u64::MAX));
}

#[test]
fn stale_and_duplicate_expiries_are_ignored() {
    let net = equal();
    let ev = Evidence::new(&net);
    let mut node = Node::new(&ev, 0, round_robin(&net));
    node.start();
    let view1 = node.timer(TimerKind::View(r(1))).unwrap();

    let out = node.fire(view1);
    assert!(out.contains(&Action::SendTimeout { view: r(1) }));
    assert_eq!(node.fire(view1), vec![], "duplicate expiry");
    let retransmit1 = node.timer(TimerKind::Retransmit(r(1))).unwrap();

    // Entering view 2 cancels both view-1 timers; their late expiries do nothing.
    let out = node.qc(1);
    assert!(out.contains(&Action::CancelTimer(retransmit1)));
    assert_eq!(node.pm.on_timer(retransmit1), vec![]);
    assert_eq!(node.pm.on_timer(view1), vec![]);
    assert_eq!(node.pm.on_timer(TimerId::new(999_999)), vec![]);
    assert_eq!(node.pm.current_view(), r(2));
}

#[test]
fn timer_ids_are_never_reused() {
    let net = equal();
    let ev = Evidence::new(&net);
    let mut node = Node::new(&ev, 3, round_robin(&net));
    node.start();
    for w in 1..8 {
        node.tc(w);
        node.advance(400);
    }
    node.advance(100_000);
    let ids: Vec<TimerId> = node
        .log
        .iter()
        .filter_map(|(_, a)| match a {
            Action::ArmTimer { id, .. } => Some(*id),
            _ => None,
        })
        .collect();
    assert!(ids.len() > 10);
    assert!(ids.windows(2).all(|w| w[0] < w[1]));
}

#[test]
fn own_timeout_is_retransmitted_every_view_timer_until_the_view_ends() {
    let net = equal();
    let ev = Evidence::new(&net);
    let mut node = Node::new(&ev, 0, round_robin(&net));
    node.start();
    node.qc(1); // view 2, k = 0, d = 1000 ms
    let out = node.advance(1000);
    assert_eq!(
        out.iter()
            .filter(|a| matches!(a, Action::SendTimeout { .. }))
            .count(),
        1
    );
    let out = node.advance(3000);
    let resent = out
        .iter()
        .filter(|a| **a == Action::RetransmitTimeout { view: r(2) })
        .count();
    assert_eq!(resent, 3);
    assert!(
        !out.iter().any(|a| matches!(a, Action::SendTimeout { .. })),
        "a retransmission is not a new signature"
    );

    let retransmit = node.timer(TimerKind::Retransmit(r(2))).unwrap();
    let out = node.qc(2);
    assert!(out.contains(&Action::CancelTimer(retransmit)));
    assert_eq!(node.advance(999), vec![]);
}

#[test]
fn invalid_timing_is_rejected_by_the_config() {
    let net = equal();
    let bad = Timing {
        delta_ms: 250,
        base_ms: 999,
        cap_ms: 30_000,
    };
    assert!(PacemakerConfig::new(bad, net.id(0)).is_err());
    assert!(PacemakerConfig::new(Timing::DEFAULT, net.id(0)).is_ok());
}

#[test]
fn restart_enters_the_view_after_the_recovered_high_qc() {
    let net = equal();
    let ev = Evidence::new(&net);
    let mut node = Node::new(&ev, 0, round_robin(&net));
    let recovered = ev.qc(41);
    let out = node.with_env(|pm, env| pm.start(&recovered, env));
    assert_eq!(entered(&out), vec![r(42)]);
    assert_eq!(view_timers(&out), vec![(42, 1000)]);

    let genesis = ev
        .certs
        .verify_certificate(&ParentCertificate::Genesis)
        .unwrap();
    let mut fresh = Node::new(&ev, 0, round_robin(&net));
    assert_eq!(
        entered(&fresh.with_env(|pm, env| pm.start(&genesis, env))),
        vec![r(1)]
    );
}

#[test]
fn qc_at_the_last_view_never_yields_a_proposal_without_entry_evidence() {
    // QC_MAX cannot be followed by a view, yet it is the highest certificate.
    // A later entry by an older QC must not produce a proposal whose justify
    // is neither QC_{v-1} nor accompanied by TC_{v-1}.
    let net = equal();
    let ev = Evidence::new(&net);
    let mut node = Node::new(&ev, 1, round_robin(&net));
    node.start();
    node.qc(u64::MAX);
    let out = node.qc(4);
    assert_eq!(entered(&out), vec![r(5)]);
    let all = node.advance(120_000);
    assert!(
        !node
            .log
            .iter()
            .any(|(_, a)| matches!(a, Action::Propose { view, .. } if *view == r(5)))
    );
    assert!(all.contains(&Action::SendTimeout { view: r(5) }));
}
