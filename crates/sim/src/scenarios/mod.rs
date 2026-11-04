//! The M2 reducer as a [`SimNode`] (D-48), and the scenarios that run it.
//! Only this module depends on the consensus crates.

mod consensus;

pub use consensus::{ConsensusNode, Leaders, Local, Setup, Violation};

use crate::cluster::{Cluster, Stop};
use crate::fixture::{Fixture, FixtureError};
use crate::network::{FixedDelay, Network};

/// What one scenario run produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub scenario: String,
    pub seed: u64,
    pub stop: Stop,
    pub end_ms: u64,
    pub heights: Vec<usize>,
    pub violations: Vec<Violation>,
    /// Trace head: equal for equal runs.
    pub trace: String,
    pub events: u64,
}

impl Outcome {
    pub fn passed(&self) -> bool {
        self.violations.is_empty()
    }
}

/// Collects the cross-node invariants every scenario checks at the end:
/// committed prefixes agree, and no validator signed conflicting statements.
pub fn check<Net: Network<sagittarius_types::ConsensusMsg>>(
    cluster: &Cluster<ConsensusNode<'_>, Net>,
) -> Vec<Violation> {
    let nodes: Vec<&ConsensusNode<'_>> = cluster.nodes().collect();
    let mut violations: Vec<Violation> = nodes.iter().flat_map(|n| n.violations.clone()).collect();
    violations.extend(consensus::prefix_violations(&nodes));
    violations.extend(consensus::signing_violations(&nodes));
    violations
}

/// Runs the scenario a fixture names. E3.5 grows this registry.
pub fn run_fixture(fixture: &Fixture) -> Result<Outcome, FixtureError> {
    let scenario = fixture.scenario()?.to_string();
    let seed = fixture.seed()?;
    match scenario.as_str() {
        "healthy" => {
            let powers: Vec<u64> = parse_list(fixture, "validators")?;
            let height: usize = fixture.parse("height")?;
            let limit: u64 = fixture.parse("limit_ms")?;
            let delay: u64 = fixture.parse("delay_ms")?;
            let setup = Setup::new(&powers);
            let parts = setup.parts();
            let mut cluster = parts.cluster(FixedDelay(delay), seed);
            for i in 0..cluster.len() {
                cluster.start(i);
            }
            let stop = cluster.run_while(limit, |c| c.nodes().all(|n| n.ledger.len() >= height));
            let mut violations = check(&cluster);
            if stop != Stop::Done {
                violations.push(Violation::NoProgress {
                    wanted: height,
                    heights: cluster.nodes().map(|n| n.ledger.len()).collect(),
                });
            }
            Ok(Outcome {
                scenario,
                seed,
                stop,
                end_ms: cluster.now(),
                heights: cluster.nodes().map(|n| n.ledger.len()).collect(),
                violations,
                trace: cluster.trace().head_hex(),
                events: cluster.delivered(),
            })
        }
        other => Err(FixtureError::Invalid {
            key: "scenario".into(),
            value: other.into(),
        }),
    }
}

fn parse_list<T: std::str::FromStr>(fixture: &Fixture, key: &str) -> Result<Vec<T>, FixtureError> {
    let raw = fixture.require(key)?;
    raw.split(',')
        .map(|v| {
            v.trim().parse().map_err(|_| FixtureError::Invalid {
                key: key.to_string(),
                value: raw.to_string(),
            })
        })
        .collect()
}
