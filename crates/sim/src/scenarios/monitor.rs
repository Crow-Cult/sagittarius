//! Per-event assertions (E3.5). After every delivered event the monitor
//! looks only at what changed on honest nodes and checks the safety
//! invariants as they happen, so a failure is pinned to the first event
//! that breaks one:
//!
//! - honest committed histories are prefix-compatible (one block per height);
//! - state roots match at every common applied height;
//! - no honest validator signs two votes in a view or two proposals in a
//!   round (one authorized block per honest slot);
//! - no committed certificate counts a forged honest vote (D-63);
//! - the applied ledger, the store's finalized tip, and the tree's committed
//!   tip never go backwards;
//! - no honest node halts, and runtime checks (execution, storage) pass;
//! - after GST, no honest node refuses an honest leader's proposal for being
//!   below its lock: the leader wait (and D-69) must give every honest
//!   leader a `justify` at least as high as every honest lock.

use std::collections::{BTreeMap, BTreeSet};

use sagittarius_safety::Authorization;
use sagittarius_types::{BlockId, BlockStore, ConsensusMsg, Digest, Height};

use super::consensus::{ConsensusNode, HonestVotes, Violation, forged_signers};
use crate::cluster::Cluster;
use crate::network::Network;

/// Where the first violation happened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FirstViolation {
    pub time: u64,
    /// Number of events delivered when it was detected.
    pub event: u64,
    pub violation: Violation,
}

#[derive(Default)]
struct Seen {
    refused_round: u64,
    ledger: usize,
    signed: usize,
    violations: usize,
    store: Height,
    committed: Height,
    halted: bool,
}

/// Incremental invariant checker over honest nodes.
#[derive(Default)]
pub struct Monitor {
    /// The first honest block and root seen at each height (index h - 1),
    /// with the node that applied it.
    canon: Vec<(BlockId, Digest, usize)>,
    votes: HonestVotes,
    /// Signed slots by validator, kind, and (epoch, view): views restart
    /// in each epoch (D-151 B3).
    slots: BTreeMap<(usize, &'static str, (u64, u64)), BlockId>,
    seen: BTreeMap<usize, Seen>,
    reported: BTreeSet<String>,
    gst: Option<u64>,
    /// The highest honest view when GST passed; lock refusals count only
    /// for views entered after it.
    gst_view: Option<u64>,
    pub violations: Vec<Violation>,
    pub first: Option<FirstViolation>,
}

impl Monitor {
    pub fn new() -> Self {
        Self::default()
    }

    /// Also checks lock refusals for views entered after `gst`.
    #[must_use]
    pub fn with_gst(mut self, gst: Option<u64>) -> Self {
        self.gst = gst;
        self
    }

    fn report(&mut self, time: u64, event: u64, v: Violation) {
        if !self.reported.insert(format!("{v:?}")) {
            return;
        }
        if self.first.is_none() {
            self.first = Some(FirstViolation {
                time,
                event,
                violation: v.clone(),
            });
        }
        self.violations.push(v);
    }

    /// Checks what changed since the last call. Returns whether any
    /// violation has been seen so far.
    pub fn observe<Net: Network<ConsensusMsg>>(
        &mut self,
        cluster: &Cluster<ConsensusNode<'_>, Net>,
    ) -> bool {
        let (time, event) = (cluster.now(), cluster.delivered());
        let honest: Vec<&ConsensusNode<'_>> = cluster.nodes().filter(|n| !n.byzantine).collect();
        // Votes first, so a block's certificate can be checked against them.
        for node in &honest {
            self.votes.entry(node.validator).or_default();
            let start = self.seen.entry(node.index).or_default().signed;
            for a in &node.signed[start..] {
                let (kind, epoch, view, block) = match a {
                    Authorization::Vote(s) => ("vote", s.epoch.get(), s.view.get(), s.block_id),
                    Authorization::Proposal(s) => {
                        ("proposal", s.epoch.get(), s.round.get(), s.block_id)
                    }
                    _ => continue,
                };
                if kind == "vote"
                    && let Some(set) = self.votes.get_mut(&node.validator)
                {
                    set.insert((view, block));
                }
                if let Some(previous) = self
                    .slots
                    .insert((node.validator, kind, (epoch, view)), block)
                    && previous != block
                {
                    let v = Violation::DoubleSign {
                        validator: node.validator,
                        kind,
                        view,
                    };
                    self.report(time, event, v);
                }
            }
            if let Some(seen) = self.seen.get_mut(&node.index) {
                seen.signed = node.signed.len();
            }
        }
        if self.gst_view.is_none() && self.gst.is_some_and(|g| time >= g) {
            self.gst_view = honest
                .iter()
                .filter_map(|n| n.state().map(|s| s.current_view().get()))
                .max();
        }
        for node in &honest {
            self.observe_node(node, time, event);
        }
        !self.violations.is_empty()
    }

    fn observe_node(&mut self, node: &ConsensusNode<'_>, time: u64, event: u64) {
        let i = node.index;
        let seen = self.seen.entry(i).or_default();
        let (ledger_from, violations_from, store_before, committed_before, halted_before) = (
            seen.ledger,
            seen.violations,
            seen.store,
            seen.committed,
            seen.halted,
        );
        let mut found = Vec::new();
        if node.ledger.len() < ledger_from {
            found.push(Violation::Regressed {
                node: i,
                cursor: "applied ledger",
            });
        }
        for h in ledger_from..node.ledger.len() {
            let block = &node.ledger[h];
            let root = node.roots.get(h).copied();
            match self.canon.get(h).copied() {
                Some((id, _, owner)) if id != block.id() => {
                    found.push(Violation::Fork {
                        height: h + 1,
                        a: owner,
                        b: i,
                    });
                }
                Some((_, canon_root, owner)) => {
                    if root.is_some_and(|r| r != canon_root) {
                        found.push(Violation::RootMismatch {
                            height: h + 1,
                            a: owner,
                            b: i,
                        });
                    }
                }
                None => {
                    if let Some(r) = root
                        && h == self.canon.len()
                    {
                        self.canon.push((block.id(), r, i));
                    }
                }
            }
            for (validator, view) in forged_signers(node.parts().net, block, &self.votes) {
                found.push(Violation::ForgedAttribution {
                    node: i,
                    validator,
                    view,
                });
            }
        }
        found.extend(node.violations.iter().skip(violations_from).cloned());
        let store = node.store.finalized_tip().map_or(Height::ZERO, |(h, _)| h);
        if store < store_before {
            found.push(Violation::Regressed {
                node: i,
                cursor: "store finalized tip",
            });
        }
        let committed = node.state().map(|s| s.committed().height);
        if committed.is_some_and(|c| c < committed_before) {
            found.push(Violation::Regressed {
                node: i,
                cursor: "tree committed tip",
            });
        }
        if let (Some(state), Some(gst_view)) = (node.state(), self.gst_view) {
            let parts = node.parts();
            let last = self.seen.get(&i).map_or(0, |s| s.refused_round);
            for round in state.lock_refusals() {
                let r = round.get();
                if r <= last.max(gst_view + 1) {
                    continue;
                }
                let leader = parts.net.leader_index(*round);
                if !parts.roles.is_byzantine(leader) {
                    found.push(Violation::LockRefusal { node: i, round: r });
                }
            }
            if let (Some(seen), Some(r)) = (self.seen.get_mut(&i), state.lock_refusals().last()) {
                seen.refused_round = seen.refused_round.max(r.get());
            }
        }
        if node.halted && !halted_before {
            found.push(Violation::Halted { node: i });
        }
        if let Some(seen) = self.seen.get_mut(&i) {
            seen.ledger = node.ledger.len();
            seen.violations = node.violations.len();
            seen.store = store.max(store_before);
            seen.committed = committed.unwrap_or(committed_before).max(committed_before);
            seen.halted = node.halted;
        }
        for v in found {
            self.report(time, event, v);
        }
    }
}
