//! E3.5: every scenario in the M3 matrix passes its assertions, including
//! the D-50 liveness bound after GST; the beyond-the-bound experiment runs
//! and is reported.

use sagittarius_sim::scenarios::{catalog::catalog, run_fixture};

#[test]
fn the_scenario_matrix_passes() {
    let mut failures = Vec::new();
    for fixture in catalog() {
        let name = fixture.get("name").unwrap().to_string();
        let outcome = run_fixture(&fixture).unwrap_or_else(|e| panic!("{name}: {e}"));
        println!(
            "{name:<24} end {:>6} ms  gst {:>5?}  bound {:>7?}  liveness {:>6?}  heights {:?}  equivocations {}  {:?}",
            outcome.end_ms,
            outcome.gst,
            outcome.bound_ms,
            outcome.liveness_ms,
            outcome.heights,
            outcome.equivocations,
            outcome.violations
        );
        if fixture.get("expect") == Some("pass") && !outcome.passed() {
            failures.push((name, outcome.violations, outcome.first));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

fn forks(fixture: &sagittarius_sim::Fixture) -> bool {
    use sagittarius_sim::scenarios::Violation;
    run_fixture(fixture).is_ok_and(|o| {
        o.violations
            .iter()
            .any(|v| matches!(v, Violation::Fork { .. }))
    })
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
