//! The M2 reducer as a [`SimNode`] (D-48), seeded clients (D-53), and the
//! scenarios that run them. Only this module depends on the consensus
//! crates.

mod clients;
mod consensus;

pub use clients::{ClientConfig, Clients, TxKind, client_signer};
pub use consensus::{ConsensusNode, DEFAULT_TX_QUEUE, Leaders, Local, Parts, Setup, Violation};

use sagittarius_types::ConsensusMsg;

use crate::cluster::{Cluster, NetStats, Stop};
use crate::fixture::{Fixture, FixtureError};
use crate::network::{FixedDelay, Network, Timeline};

/// What one scenario run produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub scenario: String,
    pub seed: u64,
    pub stop: Stop,
    pub end_ms: u64,
    /// When the network stabilized, if it did.
    pub gst: Option<u64>,
    pub heights: Vec<usize>,
    pub violations: Vec<Violation>,
    /// Trace head: equal for equal runs.
    pub trace: String,
    pub events: u64,
    pub net: NetStats,
    /// Transactions applied by the node with the shortest ledger.
    pub txs: usize,
    /// Client submissions refused by full queues, all nodes.
    pub rejected: u64,
}

impl Outcome {
    pub fn passed(&self) -> bool {
        self.violations.is_empty()
    }
}

/// Collects the cross-node invariants every scenario checks at the end:
/// committed prefixes agree, and no validator signed conflicting statements.
pub fn check<Net: Network<ConsensusMsg>>(
    cluster: &Cluster<ConsensusNode<'_>, Net>,
) -> Vec<Violation> {
    let nodes: Vec<&ConsensusNode<'_>> = cluster.nodes().collect();
    let mut violations: Vec<Violation> = nodes.iter().flat_map(|n| n.violations.clone()).collect();
    violations.extend(consensus::prefix_violations(&nodes));
    violations.extend(consensus::signing_violations(&nodes));
    violations
}

/// Honest senders whose lanes overflowed at or after `gst` (D-58): after
/// GST, no honest message may be dropped.
pub fn overflow_violations<N: crate::node::SimNode, Net>(
    cluster: &Cluster<N, Net>,
    gst: u64,
) -> Vec<Violation>
where
    Net: Network<N::Msg>,
{
    (0..cluster.len())
        .filter_map(|i| {
            let o = cluster.overflow(i);
            o.last
                .filter(|&t| t >= gst)
                .map(|last| Violation::Overflow {
                    node: i,
                    count: o.count,
                    last,
                })
        })
        .collect()
}

/// Runs the scenario a fixture names. E3.5 grows this registry.
///
/// Common keys: `validators` (stake list), `height` (the target every node
/// must reach), `limit_ms`, and optionally the client keys of
/// [`ClientConfig::from_fixture`]. Scenarios:
/// - `healthy`: fixed `delay_ms`.
/// - `network`: a fault [`Timeline`] (`delta`, `phase.N`, D-59), with
///   `delta` at most the genesis `Δ`.
pub fn run_fixture(fixture: &Fixture) -> Result<Outcome, FixtureError> {
    let scenario = fixture.scenario()?.to_string();
    let seed = fixture.seed()?;
    let powers: Vec<u64> = parse_list(fixture, "validators")?;
    let run = Run {
        scenario,
        seed,
        height: fixture.parse("height")?,
        limit: fixture.parse("limit_ms")?,
        clients: ClientConfig::from_fixture(fixture)?,
    };
    let setup = Setup::new(&powers);
    let parts = setup.parts();
    match run.scenario.as_str() {
        "healthy" => {
            let delay: u64 = fixture.parse("delay_ms")?;
            Ok(run.execute(&parts, FixedDelay(delay), Some(0)))
        }
        "network" => {
            let timeline = Timeline::from_fixture(fixture)?;
            if timeline.delta > parts.net.genesis().timing().delta_ms {
                return Err(FixtureError::Invalid {
                    key: "delta".into(),
                    value: format!("{} exceeds the genesis bound", timeline.delta),
                });
            }
            let gst = timeline.gst();
            Ok(run.execute(&parts, timeline, gst))
        }
        other => Err(FixtureError::Invalid {
            key: "scenario".into(),
            value: other.into(),
        }),
    }
}

struct Run {
    scenario: String,
    seed: u64,
    height: usize,
    limit: u64,
    clients: Option<ClientConfig>,
}

impl Run {
    fn execute<Net: Network<ConsensusMsg>>(
        self,
        parts: &Parts<'_>,
        network: Net,
        gst: Option<u64>,
    ) -> Outcome {
        let mut cluster = parts.cluster(network, self.seed);
        if let Some(config) = self.clients {
            let n = cluster.len();
            cluster = cluster.with_source(Clients::new(config, *parts.net.context(), n));
        }
        for i in 0..cluster.len() {
            cluster.start(i);
        }
        let height = self.height;
        let stop = cluster.run_while(self.limit, |c| c.nodes().all(|n| n.ledger.len() >= height));
        let heights: Vec<usize> = cluster.nodes().map(|n| n.ledger.len()).collect();
        let mut violations = check(&cluster);
        if let Some(gst) = gst {
            violations.extend(overflow_violations(&cluster, gst));
        }
        if stop != Stop::Done {
            violations.push(Violation::NoProgress {
                wanted: height,
                heights: heights.clone(),
            });
        }
        let shortest = cluster.nodes().min_by_key(|n| n.ledger.len());
        Outcome {
            scenario: self.scenario,
            seed: self.seed,
            stop,
            end_ms: cluster.now(),
            gst,
            heights,
            violations,
            trace: cluster.trace().head_hex(),
            events: cluster.delivered(),
            net: cluster.net_stats(),
            txs: shortest.map_or(0, ConsensusNode::applied_txs),
            rejected: cluster.nodes().map(|n| n.queue.rejected()).sum(),
        }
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
