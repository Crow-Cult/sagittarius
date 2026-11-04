//! The M2 reducer as a [`SimNode`] (D-48), seeded clients (D-53), and the
//! scenarios that run them. Only this module depends on the consensus
//! crates.

mod byzantine;
mod clients;
mod consensus;

pub use byzantine::{Behavior, Env, Kind, Program, Roles, Stats, Step};
pub use clients::{ClientConfig, Clients, TxKind, client_signer};
pub use consensus::{
    ConsensusNode, DEFAULT_TX_QUEUE, Exec, Leaders, Local, Parts, Setup, Violation,
};

use sagittarius_types::{ConsensusMsg, Timing};

use crate::cluster::{Cluster, NetStats, Stop};
use crate::fixture::{Fixture, FixtureError};
use crate::network::{FixedDelay, Network, Timeline};
use crate::node::NodeIndex;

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
    /// Conflicting statements Byzantine validators signed (evidence only).
    pub equivocations: usize,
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

/// Collects the cross-node invariants every scenario checks at the end,
/// over honest nodes only (D-49): no node-local violation or halt, committed
/// prefixes and state roots agree, no honest validator signed conflicting
/// statements, and no certificate counts an honest vote that was never
/// signed. Byzantine validators may do anything; see [`equivocations`].
pub fn check<Net: Network<ConsensusMsg>>(
    cluster: &Cluster<ConsensusNode<'_>, Net>,
) -> Vec<Violation> {
    let nodes: Vec<&ConsensusNode<'_>> = cluster.nodes().filter(|n| !n.byzantine).collect();
    let mut violations: Vec<Violation> = nodes.iter().flat_map(|n| n.violations.clone()).collect();
    violations.extend(
        nodes
            .iter()
            .filter(|n| n.halted)
            .map(|n| Violation::Halted { node: n.index }),
    );
    violations.extend(consensus::prefix_violations(&nodes));
    violations.extend(consensus::signing_violations(&nodes));
    violations.extend(consensus::root_violations(&nodes));
    violations.extend(consensus::attribution_violations(&nodes));
    violations
}

/// Conflicting statements signed by Byzantine validators (Twins). Evidence
/// of misbehavior, not a failure of the run.
pub fn equivocations<Net: Network<ConsensusMsg>>(
    cluster: &Cluster<ConsensusNode<'_>, Net>,
) -> Vec<Violation> {
    let nodes: Vec<&ConsensusNode<'_>> = cluster.nodes().filter(|n| n.byzantine).collect();
    consensus::signing_violations(&nodes)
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
/// Common keys: `validators` (stake list), `height` (the target every
/// honest node must reach), `limit_ms`, and optionally:
/// - `timing = Δ,base,cap` in ms (default: the D-14 genesis timing);
/// - the client keys of [`ClientConfig::from_fixture`];
/// - `twins = v,...`: a second node for each listed validator (D-49);
/// - `byzantine.N = <program>`: node `N` runs a [`Program`]; its validator
///   becomes Byzantine.
///
/// Scenarios:
/// - `healthy`: fixed `delay_ms`.
/// - `network`: a fault [`Timeline`] (`delta`, `phase.N`, D-59), with
///   `delta` at most the genesis `Δ`.
pub fn run_fixture(fixture: &Fixture) -> Result<Outcome, FixtureError> {
    let scenario = fixture.scenario()?.to_string();
    let seed = fixture.seed()?;
    let powers: Vec<u64> = parse_list(fixture, "validators")?;
    let setup = match fixture.get("timing") {
        None => Setup::new(&powers),
        Some(raw) => {
            let t: Vec<u64> = parse_list(fixture, "timing")?;
            let timing = match t[..] {
                [delta_ms, base_ms, cap_ms] => Timing {
                    delta_ms,
                    base_ms,
                    cap_ms,
                },
                _ => return Err(invalid("timing", raw)),
            };
            timing.validate().map_err(|_| invalid("timing", raw))?;
            Setup::with_timing(&powers, timing)
        }
    };
    let (roles, programs) = roles_from_fixture(fixture, powers.len())?;
    let run = Run {
        scenario,
        seed,
        height: fixture.parse("height")?,
        limit: fixture.parse("limit_ms")?,
        clients: ClientConfig::from_fixture(fixture)?,
        programs,
    };
    let parts = setup.parts_with(roles);
    match run.scenario.as_str() {
        "healthy" => {
            let delay: u64 = fixture.parse("delay_ms")?;
            Ok(run.execute(&parts, FixedDelay(delay), Some(0)))
        }
        "network" => {
            let timeline = Timeline::from_fixture(fixture)?;
            if timeline.delta > parts.net.genesis().timing().delta_ms {
                return Err(invalid(
                    "delta",
                    &format!("{} exceeds the genesis bound", timeline.delta),
                ));
            }
            let gst = timeline.gst();
            Ok(run.execute(&parts, timeline, gst))
        }
        other => Err(invalid("scenario", other)),
    }
}

fn invalid(key: &str, value: &str) -> FixtureError {
    FixtureError::Invalid {
        key: key.into(),
        value: value.into(),
    }
}

type Programs = Vec<(NodeIndex, Program)>;

fn roles_from_fixture(
    fixture: &Fixture,
    validators: usize,
) -> Result<(Roles, Programs), FixtureError> {
    let mut roles = Roles::honest(validators);
    if fixture.get("twins").is_some() {
        for v in parse_list::<usize>(fixture, "twins")? {
            if v >= validators {
                return Err(invalid("twins", &v.to_string()));
            }
            roles = roles.twin(v);
        }
    }
    let mut programs = Vec::new();
    for (key, value) in fixture.entries_with_prefix("byzantine.") {
        let node: NodeIndex = key["byzantine.".len()..]
            .parse()
            .ok()
            .filter(|&n| n < roles.layout.len())
            .ok_or_else(|| invalid(key, value))?;
        let program: Program = value.parse().map_err(|_| invalid(key, value))?;
        let validator = roles.layout[node];
        roles = roles.byzantine(validator);
        programs.push((node, program));
    }
    Ok((roles, programs))
}

struct Run {
    scenario: String,
    seed: u64,
    height: usize,
    limit: u64,
    clients: Option<ClientConfig>,
    programs: Programs,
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
            cluster = cluster.with_source(Clients::new(config, *parts.net.context()));
        }
        for (node, program) in self.programs {
            cluster.node_mut(node).set_program(program);
        }
        for i in 0..cluster.len() {
            cluster.start(i);
        }
        let height = self.height;
        let stop = cluster.run_while(self.limit, |c| honest_reach(c, height));
        let heights: Vec<usize> = cluster.nodes().map(|n| n.ledger.len()).collect();
        let mut violations = check(&cluster);
        if let Some(gst) = gst {
            violations.extend(overflow_violations(&cluster, gst).into_iter().filter(
                |v| !matches!(v, Violation::Overflow { node, .. } if cluster.node(*node).byzantine),
            ));
        }
        if stop != Stop::Done {
            violations.push(Violation::NoProgress {
                wanted: height,
                heights: heights.clone(),
            });
        }
        let shortest = cluster
            .nodes()
            .filter(|n| !n.byzantine)
            .min_by_key(|n| n.ledger.len());
        Outcome {
            scenario: self.scenario,
            seed: self.seed,
            stop,
            end_ms: cluster.now(),
            gst,
            heights,
            equivocations: equivocations(&cluster).len(),
            violations,
            trace: cluster.trace().head_hex(),
            events: cluster.delivered(),
            net: cluster.net_stats(),
            txs: shortest.map_or(0, ConsensusNode::applied_txs),
            rejected: cluster.nodes().map(|n| n.queue.rejected()).sum(),
        }
    }
}

/// Whether every honest node has applied at least `height` blocks.
pub fn honest_reach<Net: Network<ConsensusMsg>>(
    cluster: &Cluster<ConsensusNode<'_>, Net>,
    height: usize,
) -> bool {
    cluster
        .nodes()
        .filter(|n| !n.byzantine)
        .all(|n| n.ledger.len() >= height)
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
