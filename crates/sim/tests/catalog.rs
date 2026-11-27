//! E3.5: every scenario in the M3 matrix passes its assertions, including
//! the D-50 liveness bound after GST; the beyond-the-bound experiment runs
//! and is reported.

use sagittarius_sim::scenarios::run_fixture;

#[test]
fn the_scenario_matrix_passes_and_renders_the_report() {
    use sagittarius_sim::scenarios::report::{Verdict, render, run_catalog, run_dir};
    let catalog = run_catalog().unwrap();
    let failures: Vec<_> = catalog
        .iter()
        .filter(|e| !e.verdict().ok())
        .map(|e| (&e.name, &e.outcome.violations, &e.outcome.first))
        .collect();
    assert!(failures.is_empty(), "{failures:#?}");
    let asserted = catalog
        .iter()
        .filter(|e| e.verdict() == Verdict::Pass)
        .count();
    assert_eq!(
        asserted,
        catalog.len() - 1,
        "all but the experiment are asserted"
    );

    // D-101: with one validator down, at least half the healthy rate.
    let (healthy, crashed) =
        sagittarius_sim::scenarios::report::crash_rates(&catalog).expect("both scenarios ran");
    assert!(
        crashed >= healthy * sagittarius_sim::scenarios::report::MIN_CRASH_SHARE,
        "{crashed:.1} blocks/s against {healthy:.1}"
    );

    accountability(&catalog);

    // D-138: far-ahead blocks were refused, and every node still committed.
    let skew = catalog
        .iter()
        .find(|e| e.name == "clock-skew")
        .expect("the clock-skew scenario ran");
    assert!(skew.outcome.clock_refusals > 0, "{:?}", skew.outcome);

    // E6.4: the epoch scenarios ran epoch 1, with the set execution chose.
    for (name, next) in [
        ("epoch-handoff", vec![1, 1, 1, 1]),
        ("epoch-crashes", vec![1, 1, 1, 1]),
        ("epoch-set-change", vec![1, 2, 3, 4]),
    ] {
        let entry = catalog
            .iter()
            .find(|e| e.name == name)
            .unwrap_or_else(|| panic!("{name} ran"));
        assert_eq!(
            entry.outcome.epoch_powers,
            vec![vec![1, 1, 1, 1], next],
            "{name}"
        );
    }
    // E6.5: membership changes take effect at the boundary. Members are
    // genesis keys by index, then the followers'; every member of epoch 1
    // proposed in it, and no removed one did.
    for (name, members) in [
        ("epoch-add", vec![vec![0, 1, 2, 3], vec![0, 1, 2, 3, 4]]),
        ("epoch-remove", vec![vec![0, 1, 2, 3, 4], vec![0, 1, 2, 3]]),
        (
            "epoch-replace-key",
            vec![vec![0, 1, 2, 3], vec![0, 1, 2, 4]],
        ),
        (
            "epoch-partition",
            vec![vec![0, 1, 2, 3], vec![0, 1, 2, 3, 4]],
        ),
        (
            "epoch-byzantine-outgoing",
            vec![vec![0, 1, 2, 3, 4], vec![0, 1, 2, 3]],
        ),
    ] {
        let entry = catalog
            .iter()
            .find(|e| e.name == name)
            .unwrap_or_else(|| panic!("{name} ran"));
        let mut sets = entry.outcome.epoch_members.clone();
        for set in &mut sets {
            set.sort_unstable();
        }
        assert_eq!(sets, members, "{name}");
        assert_eq!(entry.outcome.epoch_proposers[1], members[1], "{name}");
    }
    // D-168: a commit above the boundary finalized only up to it.
    let handoff = catalog.iter().find(|e| e.name == "epoch-crashes").unwrap();
    assert!(handoff.outcome.bridged > 0, "{:?}", handoff.outcome);

    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("regressions");
    let regressions = run_dir(&dir).unwrap();
    let report = render(&catalog, &regressions);
    assert!(report.contains("**Result: accepted.**"), "{report}");
    for e in catalog.iter().chain(&regressions) {
        assert!(report.contains(&format!("| {} |", e.name)), "{}", e.name);
    }
    // Rendering is a pure function of the outcomes.
    assert_eq!(render(&catalog, &regressions), report);
}

fn forks(fixture: &sagittarius_sim::Fixture) -> bool {
    use sagittarius_sim::scenarios::Violation;
    run_fixture(fixture).is_ok_and(|o| {
        o.violations
            .iter()
            .any(|v| matches!(v, Violation::Fork { .. }))
    })
}

/// E9.5 (D-221, D-223): what the honest nodes' detectors caught.
fn accountability(catalog: &[sagittarius_sim::scenarios::report::Entry]) {
    // Every honest node catches every equivocation it received both
    // halves of (the run's `Uncaught` and `FalseCatch` checks
    // passed above); here, that catches happen, and what is left uncaught.
    for e in catalog {
        for (kind, &(signed, jointly, caught)) in &e.outcome.by_kind {
            assert!(caught <= jointly && jointly <= signed, "{}: {kind}", e.name);
        }
    }
    let kinds = |name: &str| {
        catalog
            .iter()
            .find(|e| e.name == name)
            .unwrap_or_else(|| panic!("{name} ran"))
            .outcome
            .by_kind
            .clone()
    };
    // Twins whose halves meet at honest nodes are caught, votes and
    // proposals alike.
    let seven = kinds("seven-two-faulty");
    assert_eq!(seven.get("vote"), Some(&(4, 4, 4)), "{seven:?}");
    assert_eq!(seven.get("proposal"), Some(&(4, 4, 4)), "{seven:?}");
    assert!(kinds("competing-forks")["vote"].2 > 0);
    // A split proposal is seen by honest nodes only between them, so no
    // single node catches it; it forks nothing (the run passed).
    let split = kinds("twins-livelessness");
    assert_eq!(split["proposal"].2, 0, "{split:?}");
    assert!(split["proposal"].1 > 0, "{split:?}");
}

/// Two Byzantine validators of four (3B >= W) break safety: the
/// experiment forks. The failure is pinned to its first event, and the
/// minimizer shrinks the fixture to what still forks.
#[test]
fn beyond_the_bound_forks_and_minimizes() {
    use sagittarius_sim::scenarios::catalog::find;
    let fixture = find("beyond-the-bound").unwrap();
    let outcome = run_fixture(&fixture).unwrap();
    let first = outcome.first.clone().expect("a violation");
    assert!(forks(&fixture));

    // Stopping one millisecond before the first violation finds none.
    let mut before = fixture.clone();
    before.set("limit_ms", first.time - 1);
    let early = run_fixture(&before).unwrap();
    assert!(early.first.is_none(), "{:?}", early.first);

    let (small, tried) = sagittarius_sim::minimize(&fixture, forks);
    println!("tried {tried}\n{small}");
    assert!(forks(&small));
    assert!(small.keys().count() < fixture.keys().count());
    assert!(
        small.get("clients").is_none(),
        "clients are not needed to fork"
    );
}

/// Two silent validators of four leave no quorum: after GST nothing
/// commits, and the run reports the missed liveness bound.
#[test]
fn a_missed_liveness_bound_is_reported() {
    use sagittarius_sim::scenarios::{Violation, catalog::find};
    let mut fixture = find("faulty-leader").unwrap();
    fixture.set("byzantine.1", "silent");
    let outcome = run_fixture(&fixture).unwrap();
    let bound = outcome.bound_ms.unwrap();
    assert!(outcome.end_ms >= 120_000.min(bound));
    assert!(
        outcome.violations.iter().any(|v| matches!(
            v,
            Violation::SlowLiveness {
                measured_ms: None,
                ..
            }
        )),
        "{:?}",
        outcome.violations
    );
}

/// D-138: on version 2 with every clock agreeing, no proposal is refused;
/// one clock beyond the bound only costs its own views.
#[test]
fn clocks_within_the_bound_refuse_nothing() {
    use sagittarius_sim::scenarios::catalog::find;
    let mut fixture = find("clock-skew").unwrap();
    for n in 0..3 {
        fixture.set(&format!("skew.{n}"), 0);
    }
    let outcome = run_fixture(&fixture).unwrap();
    assert!(outcome.passed(), "{:?}", outcome.violations);
    assert_eq!(outcome.clock_refusals, 0);
    // Only the far-ahead node's blocks are refused: 0 ahead by 5 s.
    let mut ahead = find("clock-skew").unwrap();
    ahead.set("skew.1", 0);
    ahead.set("skew.2", 0);
    let outcome = run_fixture(&ahead).unwrap();
    assert!(outcome.passed(), "{:?}", outcome.violations);
    assert!(outcome.clock_refusals > 0);
}
