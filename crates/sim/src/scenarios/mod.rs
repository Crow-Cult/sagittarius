//! The M2 reducer as a [`SimNode`] (D-48), seeded clients (D-53), and the
//! scenarios that run them. Only this module depends on the consensus
//! crates.

mod accountability;
mod byzantine;
pub mod catalog;
mod clients;
mod consensus;
pub mod liveness;
mod monitor;
pub mod report;

pub use byzantine::{Behavior, Env, Kind, Program, Roles, Stats, Step};
pub use clients::{ClientConfig, Clients, TxKind, client_signer};
pub use consensus::{
    ConsensusNode, DEFAULT_TX_QUEUE, Exec, Leaders, Local, Parts, Setup, Violation,
};
pub use monitor::{FirstViolation, Monitor};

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
    /// When the network stabilized and every crashed node that restarts
    /// was back, if that happened.
    pub gst: Option<u64>,
    pub heights: Vec<usize>,
    /// The lowest ledger height among honest nodes.
    pub honest_height: usize,
    pub violations: Vec<Violation>,
    /// Conflicting statements Byzantine validators signed (evidence only).
    pub equivocations: usize,
    /// E9.5 (D-221): equivocations honest nodes caught (offender, kind,
    /// epoch and slot), counted once however many caught them.
    pub caught: usize,
    /// E9.5: Byzantine equivocations by kind (`proposal`, `vote`,
    /// `state`): signed; both halves received by honest nodes between them;
    /// caught (both halves at one node).
    pub by_kind: std::collections::BTreeMap<&'static str, (usize, usize, usize)>,
    /// Trace head: equal for equal runs.
    pub trace: String,
    pub events: u64,
    pub net: NetStats,
    /// Transactions applied by the node with the shortest ledger.
    pub txs: usize,
    /// Client submissions refused by full queues, all nodes.
    pub rejected: u64,
    /// The liveness bound after GST (D-50), when the scenario checks one.
    pub bound_ms: Option<u64>,
    /// Time from GST until every honest node that was up had committed a
    /// new block.
    pub liveness_ms: Option<u64>,
    /// The first event at which an invariant broke, if any.
    pub first: Option<FirstViolation>,
    /// Proposals honest nodes refused for a timestamp too far ahead of their
    /// clock (D-138), the last 64 per node at most.
    pub clock_refusals: usize,
    /// The voting powers, in set order, of each epoch the node with the
    /// shortest ledger has run (D-165).
    pub epoch_powers: Vec<Vec<u64>>,
    /// The members of each epoch's set, in set order: genesis keys by
    /// index, then the followers' (D-153).
    pub epoch_members: Vec<Vec<usize>>,
    /// The members that proposed a block of each epoch, ascending.
    pub epoch_proposers: Vec<Vec<usize>>,
    /// Finality batches, over honest nodes, whose commit proof bridged
    /// suffix blocks above an epoch boundary (D-168).
    pub bridged: u64,
}

impl Outcome {
    pub fn passed(&self) -> bool {
        self.violations.is_empty()
    }
}

/// Collects the cross-node invariants every scenario checks at the end,
/// over honest nodes only (D-49): no node-local violation or halt, committed
/// prefixes and state roots agree, every finalized block is of its height's
/// epoch, no honest validator signed conflicting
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
    violations.extend(consensus::epoch_violations(&nodes));
    violations.extend(consensus::certificate_violations(&nodes));
    violations.extend(consensus::tree_certificate_violations(&nodes));
    violations.extend(consensus::attribution_violations(&nodes));
    violations.extend(false_catches(&nodes));
    violations
}

/// E9.5 (D-221): an honest node's catches of honest validators. An honest
/// key must never be slashable, whatever crashes, restarts and partitions.
fn false_catches(nodes: &[&ConsensusNode<'_>]) -> Vec<Violation> {
    let mut out = Vec::new();
    for node in nodes {
        // Every pair this node received is caught (D-221), and nothing
        // else is.
        for (validator, slot, _) in node.detector.caught.difference(&node.detector.catchable) {
            out.push(Violation::FalseCatch {
                node: node.index,
                validator: node.parts().net.member_of(validator).unwrap_or(usize::MAX),
                kind: kind_of(*slot),
            });
        }
        for (validator, slot, _) in node.detector.catchable.difference(&node.detector.caught) {
            out.push(Violation::Uncaught {
                node: node.index,
                validator: node.parts().net.member_of(validator).unwrap_or(usize::MAX),
                kind: kind_of(*slot),
            });
        }
        let parts = node.parts();
        for (validator, slot, _) in &node.detector.caught {
            let Some(index) = parts.net.member_of(validator) else {
                continue;
            };
            if !parts.roles.is_byzantine(index) {
                out.push(Violation::FalseCatch {
                    node: node.index,
                    validator: index,
                    kind: kind_of(*slot),
                });
            }
        }
    }
    out
}

fn kind_of(slot: sagittarius_types::Slot) -> &'static str {
    match slot {
        sagittarius_types::Slot::Proposal(_) => "proposal",
        sagittarius_types::Slot::Vote(_) => "vote",
        sagittarius_types::Slot::State(..) => "state",
    }
}

/// E9.5: Byzantine equivocations signed, and caught by honest nodes, by
/// kind.
pub fn by_kind<Net: Network<ConsensusMsg>>(
    cluster: &Cluster<ConsensusNode<'_>, Net>,
) -> std::collections::BTreeMap<&'static str, (usize, usize, usize)> {
    let mut out: std::collections::BTreeMap<&'static str, (usize, usize, usize)> =
        std::collections::BTreeMap::new();
    for v in equivocations(cluster) {
        if let Violation::DoubleSign { kind, .. } = v {
            out.entry(kind).or_default().0 += 1;
        }
    }
    let caught: std::collections::BTreeSet<_> = cluster
        .nodes()
        .filter(|n| !n.byzantine)
        .flat_map(|n| n.detector.caught.iter().copied())
        .collect();
    for (_, slot, _) in caught {
        out.entry(kind_of(slot)).or_default().2 += 1;
    }
    // Between honest nodes: slots for which two distinct genuine
    // statements arrived, at one node or at two.
    let mut jointly: std::collections::BTreeMap<_, std::collections::BTreeSet<&String>> =
        std::collections::BTreeMap::new();
    for node in cluster.nodes().filter(|n| !n.byzantine) {
        for (catch, what) in &node.detector.ever {
            jointly.entry(*catch).or_default().insert(what);
        }
    }
    for ((_, slot, _), whats) in jointly {
        if whats.len() >= 2 {
            out.entry(kind_of(slot)).or_default().1 += 1;
        }
    }
    out
}

/// E9.5 (D-221): the distinct equivocations honest nodes caught.
pub fn caught<Net: Network<ConsensusMsg>>(cluster: &Cluster<ConsensusNode<'_>, Net>) -> usize {
    cluster
        .nodes()
        .filter(|n| !n.byzantine)
        .flat_map(|n| n.detector.caught.iter().copied())
        .collect::<std::collections::BTreeSet<_>>()
        .len()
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
/// - `crash.N = node@down..up` (or `node@down..` to stay down): node crash
///   and restart times in ms;
/// - `lanes = n`: per-sender lane capacity (D-58);
/// - `liveness = off`: skip the D-50 bound (for experiments);
/// - `app = exchange`: the devnet exchange with every client funded and
///   client 0 its faucet; clients send orders (D-126);
/// - `version = n`: protocol version `n` (D-154), the builder's default
///   otherwise; version 2 stamps blocks and tags payload entries;
/// - `skew.N = ms`: node `N`'s clock offset from virtual time, signed
///   (D-156);
/// - `followers = n`: `n` more keys outside the genesis set, one node each
///   (node indices after the validators'), which follow by committed ranges
///   until a set holds them (D-153, D-172);
/// - `set_change.E = p,...` (version 2): while epoch `E` has no pending set,
///   every proposer puts a set change to the next epoch at the front of its
///   batches: member `i` (genesis keys in set order, then the followers'
///   keys) at power `p[i]`, left out at 0, signed by every genesis
///   validator (D-149, D-161).
///
/// Scenarios:
/// - `healthy`: fixed `delay_ms`.
/// - `network`: a fault [`Timeline`] (`delta`, `phase.N`, D-59), with
///   `delta` at most the genesis `Δ`.
pub fn run_fixture(fixture: &Fixture) -> Result<Outcome, FixtureError> {
    let scenario = fixture.scenario()?.to_string();
    let seed = fixture.seed()?;
    let powers: Vec<u64> = parse_list(fixture, "validators")?;
    let timing = match fixture.get("timing") {
        None => None,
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
            Some(timing)
        }
    };
    let clients = ClientConfig::from_fixture(fixture)?;
    let setup = match (fixture.get("app"), timing) {
        (None | Some("key-value"), None) => Setup::new(&powers),
        (None | Some("key-value"), Some(timing)) => Setup::with_timing(&powers, timing),
        (Some("exchange"), timing) => Setup::exchange(
            &powers,
            timing.unwrap_or(Timing::DEFAULT),
            clients.map_or(0, |c| c.clients),
        ),
        (Some(other), _) => return Err(invalid("app", other)),
    };
    // D-153: keys outside the genesis set, one node each, as followers.
    let extra: usize = match fixture.get("followers") {
        None => 0,
        Some(_) => fixture.parse("followers")?,
    };
    let setup = setup.with_extra(extra);
    let members = powers.len() + extra;
    let setup = match fixture.get("version") {
        None => setup,
        Some(raw) => match raw.parse::<u16>() {
            Ok(version) if version <= sagittarius_config::MAX_PROTOCOL_VERSION => {
                setup.at_version(&powers, version).with_extra(extra)
            }
            _ => return Err(invalid("version", raw)),
        },
    };
    let (roles, programs) = roles_from_fixture(fixture, members)?;
    let run = Run {
        scenario,
        seed,
        height: fixture.parse("height")?,
        limit: fixture.parse("limit_ms")?,
        clients,
        programs,
        crashes: crashes_from_fixture(fixture, roles.layout.len())?,
        lanes: match fixture.get("lanes") {
            Some(_) => Some(fixture.parse("lanes")?),
            None => None,
        },
        liveness: fixture.get("liveness") != Some("off"),
        slow: node_values(fixture, "slow.", members)?,
        skew: node_values(fixture, "skew.", members)?,
        min_led: node_values(fixture, "min_led.", powers.len())?,
        set_changes: set_changes_from_fixture(fixture, members)?,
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

/// `prefix.N = value` entries for nodes below `nodes`.
fn node_values<T: std::str::FromStr>(
    fixture: &Fixture,
    prefix: &str,
    nodes: usize,
) -> Result<Vec<(NodeIndex, T)>, FixtureError> {
    fixture
        .entries_with_prefix(prefix)
        .map(|(key, value)| {
            let node = key[prefix.len()..]
                .parse::<NodeIndex>()
                .ok()
                .filter(|&n| n < nodes);
            match (node, value.parse::<T>()) {
                (Some(node), Ok(v)) => Ok((node, v)),
                _ => Err(invalid(key, value)),
            }
        })
        .collect()
}

fn set_changes_from_fixture(
    fixture: &Fixture,
    validators: usize,
) -> Result<Vec<(u64, Vec<u64>)>, FixtureError> {
    fixture
        .entries_with_prefix("set_change.")
        .map(|(key, value)| {
            let epoch = key["set_change.".len()..].parse::<u64>().ok();
            let powers: Option<Vec<u64>> =
                value.split(',').map(|p| p.trim().parse().ok()).collect();
            match (epoch, powers) {
                (Some(epoch), Some(powers)) if powers.len() == validators => Ok((epoch, powers)),
                _ => Err(invalid(key, value)),
            }
        })
        .collect()
}

/// The payload entry of a set change to epoch `epoch + 1`: member `i` of
/// `net` (genesis keys in set order, then the extra ones) at `powers[i]`,
/// left out at 0; signed by every genesis validator over epoch `epoch`'s
/// statement, so valid while the set is still the genesis one.
fn set_change_entry(net: &sagittarius_testkit::TestNetwork, epoch: u64, powers: &[u64]) -> Vec<u8> {
    let validators = powers
        .iter()
        .enumerate()
        .filter(|(_, p)| **p > 0)
        .map(|(i, &power)| net.entry(i, power))
        .collect();
    net.set_change_entry(sagittarius_types::EpochNumber::new(epoch), validators)
}

/// A node's crash and optional restart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Crash {
    pub node: NodeIndex,
    pub down: u64,
    pub up: Option<u64>,
}

fn crashes_from_fixture(fixture: &Fixture, nodes: usize) -> Result<Vec<Crash>, FixtureError> {
    let mut out = Vec::new();
    for (key, value) in fixture.entries_with_prefix("crash.") {
        let parsed = (|| {
            let (node, range) = value.split_once('@')?;
            let (down, up) = range.split_once("..")?;
            let node: NodeIndex = node.trim().parse().ok().filter(|&n| n < nodes)?;
            let down: u64 = down.trim().parse().ok()?;
            let up = match up.trim() {
                "" => None,
                u => Some(u.parse::<u64>().ok().filter(|&u| u > down)?),
            };
            Some(Crash { node, down, up })
        })();
        out.push(parsed.ok_or_else(|| invalid(key, value))?);
    }
    Ok(out)
}

struct Run {
    scenario: String,
    seed: u64,
    height: usize,
    limit: u64,
    clients: Option<ClientConfig>,
    programs: Programs,
    crashes: Vec<Crash>,
    lanes: Option<usize>,
    liveness: bool,
    /// `slow.N = ms`: honest node `N` sends everything this much later.
    slow: Vec<(NodeIndex, u64)>,
    /// `skew.N = ms`: node `N`'s clock runs this far ahead (negative:
    /// behind) of virtual time (D-156).
    skew: Vec<(NodeIndex, i64)>,
    /// `min_led.N = percent`: honest validator `N` proposes at least this
    /// share of the finalized blocks in its D-13 views after the activity
    /// window (D-104).
    min_led: Vec<(NodeIndex, u32)>,
    /// `set_change.E = powers`: the new powers proposed during epoch `E`.
    set_changes: Vec<(u64, Vec<u64>)>,
}

impl Run {
    /// Honest stake that is up after `gst`, as a share of all stake.
    fn honest_share(&self, parts: &Parts<'_>, gst: u64) -> f64 {
        let net = parts.net;
        let roles = &parts.roles;
        let faulty: std::collections::BTreeSet<usize> = roles
            .byzantine
            .iter()
            .copied()
            .chain(
                self.crashes
                    .iter()
                    .filter(|c| c.up.is_none_or(|u| u > gst))
                    .map(|c| roles.layout[c.node]),
            )
            .collect();
        let total: u64 = (0..net.len()).map(|v| net.power(v)).sum();
        let honest: u64 = (0..net.len())
            .filter(|v| !faulty.contains(v))
            .map(|v| net.power(v))
            .sum();
        #[allow(clippy::cast_precision_loss)]
        let share = honest as f64 / total as f64;
        share
    }

    /// D-104: `min_led` validators that proposed too few of the finalized
    /// blocks in their D-13 views above the activity window, judged on the
    /// longest honest ledger.
    fn sidelined<Net: Network<ConsensusMsg>>(
        &self,
        parts: &Parts<'_>,
        cluster: &Cluster<ConsensusNode<'_>, Net>,
    ) -> Vec<Violation> {
        let Some(ledger) = cluster
            .nodes()
            .filter(|n| !n.byzantine)
            .map(|n| &n.ledger)
            .max_by_key(|l| l.len())
        else {
            return Vec::new();
        };
        let net = parts.net;
        self.min_led
            .iter()
            .filter_map(|&(validator, min_percent)| {
                let id = net.id(validator);
                let slots: Vec<_> = ledger
                    .iter()
                    .filter(|b| b.height().get() > sagittarius_consensus::WINDOW)
                    .filter(|b| net.leader_index(b.round()) == validator)
                    .collect();
                let led = slots.iter().filter(|b| b.header().proposer == id).count();
                (slots.is_empty() || led * 100 < slots.len() * min_percent as usize).then_some(
                    Violation::Sidelined {
                        validator,
                        led,
                        slots: slots.len(),
                        min_percent,
                    },
                )
            })
            .collect()
    }

    /// Runs until the target height (and, with a bound, progress after GST),
    /// the limit, or the first violation, applying crashes and restarts on
    /// schedule and checking invariants after every event.
    fn drive<Net: Network<ConsensusMsg>>(
        &self,
        cluster: &mut Cluster<ConsensusNode<'_>, Net>,
        gst: Option<u64>,
        bound: Option<u64>,
    ) -> (Stop, Monitor, Option<u64>) {
        let mut steps: Vec<(u64, NodeIndex, bool)> = self
            .crashes
            .iter()
            .flat_map(|c| {
                std::iter::once((c.down, c.node, false)).chain(c.up.map(|u| (u, c.node, true)))
            })
            .collect();
        steps.sort_unstable();
        let mut steps = steps.into_iter().peekable();
        let height = self.height;
        let mut monitor = Monitor::new().with_gst(gst.filter(|_| self.liveness));
        let mut base: Option<Vec<usize>> = None;
        let mut liveness_ms = None;
        let stop = loop {
            let gst_pending = bound.is_some() && base.is_none();
            let mut until = self.limit;
            if let Some(&(t, ..)) = steps.peek() {
                until = until.min(t);
            }
            if gst_pending && let Some(g) = gst {
                until = until.min(g);
            }
            let stop = cluster.run_while(until, |c| {
                if monitor.observe(c) {
                    return true;
                }
                if let (Some(base), None, Some(g)) = (&base, liveness_ms, gst)
                    && c.nodes()
                        .all(|n| n.byzantine || !c.is_up(n.index) || n.ledger.len() > base[n.index])
                {
                    liveness_ms = Some(c.now().saturating_sub(g));
                }
                (bound.is_none() || liveness_ms.is_some()) && honest_reach(c, height)
            });
            if stop != Stop::Horizon || cluster.now() >= self.limit {
                break stop;
            }
            let now = cluster.now();
            if gst_pending && gst.is_some_and(|g| now >= g) {
                base = Some(cluster.nodes().map(|n| n.ledger.len()).collect());
            }
            while let Some(&(t, node, up)) = steps.peek() {
                if t > now {
                    break;
                }
                steps.next();
                if up {
                    cluster.start(node);
                } else if cluster.is_up(node) {
                    cluster.crash(node);
                }
            }
        };
        (stop, monitor, liveness_ms)
    }

    /// Hands each node its fixture settings: Byzantine programs, slowness,
    /// clock skew and set changes to propose.
    fn configure<Net: Network<ConsensusMsg>>(
        &mut self,
        cluster: &mut Cluster<ConsensusNode<'_>, Net>,
        parts: &Parts<'_>,
    ) {
        for (node, program) in std::mem::take(&mut self.programs) {
            cluster.node_mut(node).set_program(program);
        }
        for &(node, ms) in &self.slow {
            cluster.node_mut(node).slow_ms = ms;
        }
        for &(node, ms) in &self.skew {
            cluster.node_mut(node).clock_skew_ms = ms;
        }
        let set_changes: Vec<(u64, Vec<u8>)> = self
            .set_changes
            .iter()
            .map(|(epoch, powers)| (*epoch, set_change_entry(parts.net, *epoch, powers)))
            .collect();
        for i in 0..cluster.len() {
            cluster.node_mut(i).set_changes.clone_from(&set_changes);
        }
    }

    fn execute<Net: Network<ConsensusMsg>>(
        mut self,
        parts: &Parts<'_>,
        network: Net,
        gst: Option<u64>,
    ) -> Outcome {
        let mut cluster = parts.cluster(network, self.seed);
        if let Some(lanes) = self.lanes {
            cluster = cluster.with_lane_capacity(lanes);
        }
        if let Some(config) = self.clients {
            let clients = Clients::new(config, *parts.net.context());
            let exchange = matches!(
                parts.net.genesis().application(),
                sagittarius_config::Application::Exchange(_)
            );
            cluster = cluster.with_source(if exchange {
                clients.for_exchange()
            } else {
                clients
            });
        }
        // The bound runs from the later of GST and the last restart; nodes
        // that never restart count as faulty (D-50).
        let gst = gst.map(|g| self.crashes.iter().filter_map(|c| c.up).fold(g, u64::max));
        let bound = match gst {
            Some(gst) if self.liveness => {
                liveness::bound_ms(parts.net.genesis().timing(), self.honest_share(parts, gst))
            }
            _ => None,
        };
        self.configure(&mut cluster, parts);
        for i in 0..cluster.len() {
            cluster.start(i);
        }
        let (stop, monitor, liveness_ms) = self.drive(&mut cluster, gst, bound);
        let heights: Vec<usize> = cluster.nodes().map(|n| n.ledger.len()).collect();
        let mut violations = monitor.violations.clone();
        for v in check(&cluster) {
            if !violations.contains(&v) {
                violations.push(v);
            }
        }
        if let Some(gst) = gst {
            violations.extend(overflow_violations(&cluster, gst).into_iter().filter(
                |v| !matches!(v, Violation::Overflow { node, .. } if cluster.node(*node).byzantine),
            ));
        }
        if let Some(bound_ms) = bound
            && liveness_ms.is_none_or(|m| m > bound_ms)
        {
            violations.push(Violation::SlowLiveness {
                bound_ms,
                measured_ms: liveness_ms,
            });
        }
        violations.extend(self.sidelined(parts, &cluster));
        if monitor.first.is_none() && !honest_reach(&cluster, self.height) {
            violations.push(Violation::NoProgress {
                wanted: self.height,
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
            honest_height: shortest.map_or(0, |n| n.ledger.len()),
            equivocations: equivocations(&cluster).len(),
            caught: caught(&cluster),
            by_kind: by_kind(&cluster),
            violations,
            trace: cluster.trace().head_hex(),
            events: cluster.delivered(),
            net: cluster.net_stats(),
            txs: shortest.map_or(0, ConsensusNode::applied_txs),
            rejected: cluster.nodes().map(|n| n.queue.rejected()).sum(),
            bound_ms: bound,
            liveness_ms,
            first: monitor.first,
            clock_refusals: cluster
                .nodes()
                .filter(|n| !n.byzantine)
                .map(ConsensusNode::clock_refusals)
                .sum(),
            epoch_powers: shortest.map_or_else(Vec::new, ConsensusNode::epoch_powers),
            epoch_members: shortest.map_or_else(Vec::new, ConsensusNode::epoch_members),
            epoch_proposers: shortest.map_or_else(Vec::new, ConsensusNode::epoch_proposers),
            bridged: cluster
                .nodes()
                .filter(|n| !n.byzantine)
                .map(|n| n.bridged)
                .sum(),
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
