//! E3.1 with the real reducer: healthy runs commit, replay is exact, a
//! changed schedule is located to one event, and fixtures replay.

use std::path::Path;

use sagittarius_sim::scenarios::{Setup, Violation, check, run_fixture};
use sagittarius_sim::{Cluster, FixedDelay, Fixture, Stop};

fn healthy(seed: u64, delay: u64, height: usize) -> (Stop, String, Vec<usize>, Vec<Violation>) {
    let setup = Setup::new(&[1, 2, 3, 4]);
    let parts = setup.parts();
    let mut cluster = parts.cluster(FixedDelay(delay), seed);
    for i in 0..cluster.len() {
        cluster.start(i);
    }
    let stop = cluster.run_while(30_000, |c: &Cluster<_, _>| {
        c.nodes().all(|n| n.ledger.len() >= height)
    });
    let heights = cluster.nodes().map(|n| n.ledger.len()).collect();
    (stop, cluster.trace().head_hex(), heights, check(&cluster))
}

#[test]
fn a_healthy_cluster_commits_and_replays_exactly() {
    let (stop, trace, heights, violations) = healthy(1, 10, 20);
    assert_eq!(stop, Stop::Done, "{heights:?}");
    assert!(violations.is_empty(), "{violations:?}");
    assert_eq!(healthy(1, 10, 20).1, trace, "same seed, same trace");
}

#[test]
fn a_changed_schedule_is_located_to_its_first_event() {
    let setup = Setup::new(&[1, 1, 1, 1]);
    let parts = setup.parts();
    let run = |delay| {
        let mut c = parts.cluster(FixedDelay(delay), 7);
        for i in 0..c.len() {
            c.start(i);
        }
        c.run_until(400);
        c
    };
    let (a, b) = (run(10), run(11));
    let d = a
        .trace()
        .first_divergence(b.trace())
        .expect("delays differ");
    // Starts and the leader's local steps (payload, journal, signing) are the
    // same; the runs part at the first message delivery.
    let first_message = a
        .trace()
        .steps()
        .iter()
        .position(|s| s.label.starts_with("Message"))
        .unwrap() as u64;
    assert!(first_message > 4);
    assert_eq!(d.index, first_message, "{d}");
    assert!(d.left.unwrap().time < d.right.unwrap().time);
    assert_eq!(a.trace().first_divergence(run(10).trace()), None);
}

#[test]
fn a_node_crashed_and_restarted_rejoins_without_violations() {
    let setup = Setup::new(&[1, 1, 1, 1]);
    let parts = setup.parts();
    let mut c = parts.cluster(FixedDelay(5), 3);
    for i in 0..c.len() {
        c.start(i);
    }
    c.run_until(150);
    c.crash(2);
    c.run_until(400);
    c.start(2);
    let stop = c.run_while(30_000, |c| c.nodes().all(|n| n.ledger.len() >= 25));
    assert_eq!(stop, Stop::Done);
    assert!(check(&c).is_empty(), "{:?}", check(&c));
}

/// Every fixture in `regressions/` replays to its recorded expectation.
#[test]
fn regression_fixtures_replay() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("regressions");
    let fixtures = Fixture::load_dir(&dir).unwrap();
    assert!(!fixtures.is_empty());
    for (name, fixture) in fixtures {
        let outcome = run_fixture(&fixture).unwrap_or_else(|e| panic!("{name}: {e}"));
        match fixture.require("expect").unwrap() {
            "pass" => assert!(outcome.passed(), "{name}: {:?}", outcome.violations),
            // A saved counterexample (beyond the fault bound): it must still fork.
            "fork" => assert!(
                outcome
                    .violations
                    .iter()
                    .any(|v| matches!(v, Violation::Fork { .. })),
                "{name}: {:?}",
                outcome.violations
            ),
            other => panic!("{name}: unknown expectation {other}"),
        }
        // A pinned trace head detects any change in behavior. If the change is
        // intended, re-record the fixture's `trace` with the value printed here.
        if let Some(trace) = fixture.get("trace") {
            assert_eq!(
                outcome.trace, trace,
                "{name}: trace changed (events {}, end {} ms)",
                outcome.events, outcome.end_ms
            );
        }
    }
}
