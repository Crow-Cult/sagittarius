//! Byzantine validators (D-49). Equivocation comes from Twins: two honest
//! reducers holding one key (see [`Roles::twin`]). Every other deviation is a
//! [`Behavior`]: a filter on the messages a real reducer sends, which can
//! drop, delay, redirect, replay, corrupt, or forge them. A Byzantine node
//! signs only with its own key, so it cannot produce an honest validator's
//! signature; forged attributions must be rejected by verification.
//!
//! Behaviors are written as specs, for fixtures and reports:
//!
//! ```text
//! silent                            send nothing at all
//! withhold=votes,proposals          drop these kinds (also newviews,
//!                                   timeouts, tcs, sync)
//! delay=newviews,proposals:300      hold these kinds back 300 ms
//! split=1,2                         proposals reach only nodes 1 and 2
//! replay=200                        per mille: also resend an old message
//! corrupt=100                       per mille: flip a byte in the encoding
//! impersonate                       also send votes relabeled as others'
//! flood=50                          send every message 50 times
//! omit=3                            leave validator 3's vote out of the
//!                                   QC in its own proposals when the rest
//!                                   still reach quorum, and re-sign (D-103)
//! lie-tree                          sign state votes under commitment 2 for
//!                                   a root one bit off its own (D-203)
//! ```
//!
//! Words combine left to right: `withhold=votes replay=300`.

use std::collections::{BTreeSet, VecDeque};
use std::fmt;

use sagittarius_crypto::Blake3Hasher;
use sagittarius_testkit::TestNetwork;
use sagittarius_types::{
    CertificateProof, ConsensusMsg, Encode, ParentCertificate, Proposal, QuorumCertificate,
    SignerBitmap, decode_exact_with,
};

use crate::node::NodeIndex;
use crate::rng::Rng;

/// Which nodes run which validator key, and which validators are Byzantine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Roles {
    /// Validator index of each node.
    pub layout: Vec<usize>,
    pub byzantine: BTreeSet<usize>,
}

impl Roles {
    /// One honest node per validator.
    pub fn honest(validators: usize) -> Self {
        Self {
            layout: (0..validators).collect(),
            byzantine: BTreeSet::new(),
        }
    }

    /// Adds a second node running `validator`'s key (its twin) and marks the
    /// validator Byzantine. The twin's node index is the next free one.
    #[must_use]
    pub fn twin(mut self, validator: usize) -> Self {
        self.layout.push(validator);
        self.byzantine.insert(validator);
        self
    }

    /// Marks `validator` Byzantine (it runs a [`Behavior`]).
    #[must_use]
    pub fn byzantine(mut self, validator: usize) -> Self {
        self.byzantine.insert(validator);
        self
    }

    pub fn is_byzantine(&self, validator: usize) -> bool {
        self.byzantine.contains(&validator)
    }

    /// Nodes running `validator`'s key.
    pub fn nodes_of(&self, validator: usize) -> impl Iterator<Item = NodeIndex> + '_ {
        self.layout
            .iter()
            .enumerate()
            .filter(move |(_, v)| **v == validator)
            .map(|(i, _)| i)
    }
}

/// What a behavior sees while filtering one message.
pub struct Env<'a> {
    pub now: u64,
    pub rng: &'a mut Rng,
    pub net: &'a TestNetwork,
    /// This node's validator index.
    pub validator: usize,
    /// Number of nodes.
    pub nodes: usize,
}

/// A deviation on a real reducer's outgoing messages.
pub trait Behavior {
    /// What actually leaves for `to`: zero or more `(extra delay, message)`.
    fn outgoing(
        &mut self,
        env: &mut Env<'_>,
        to: NodeIndex,
        msg: ConsensusMsg,
    ) -> Vec<(u64, ConsensusMsg)>;

    /// Sees every message this node receives (for replay).
    fn incoming(&mut self, _msg: &ConsensusMsg) {}
}

/// Message kinds, as behaviors name them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Proposals,
    Votes,
    Timeouts,
    Tcs,
    NewViews,
    Sync,
}

impl Kind {
    pub fn of(msg: &ConsensusMsg) -> Self {
        match msg {
            ConsensusMsg::Proposal(_) => Self::Proposals,
            ConsensusMsg::Vote(_) => Self::Votes,
            ConsensusMsg::Timeout(_) => Self::Timeouts,
            ConsensusMsg::TimeoutCertificate(_) => Self::Tcs,
            ConsensusMsg::NewView(_) => Self::NewViews,
            // The simulator never gossips transactions (D-87); its clients
            // submit to nodes directly (D-62).
            ConsensusMsg::SyncRequest(_)
            | ConsensusMsg::SyncResponse(_)
            | ConsensusMsg::Transactions(_)
            | ConsensusMsg::StateVote(_)
            | ConsensusMsg::SnapshotRequest(_)
            | ConsensusMsg::SnapshotResponse(_)
            | ConsensusMsg::SetChange(_)
            | ConsensusMsg::Entries(_) => Self::Sync,
        }
    }

    fn parse(s: &str) -> Result<Self, String> {
        Ok(match s {
            "proposals" => Self::Proposals,
            "votes" => Self::Votes,
            "timeouts" => Self::Timeouts,
            "tcs" => Self::Tcs,
            "newviews" => Self::NewViews,
            "sync" => Self::Sync,
            _ => return Err(format!("unknown message kind `{s}`")),
        })
    }

    fn name(self) -> &'static str {
        match self {
            Self::Proposals => "proposals",
            Self::Votes => "votes",
            Self::Timeouts => "timeouts",
            Self::Tcs => "tcs",
            Self::NewViews => "newviews",
            Self::Sync => "sync",
        }
    }

    const ALL: [Self; 6] = [
        Self::Proposals,
        Self::Votes,
        Self::Timeouts,
        Self::Tcs,
        Self::NewViews,
        Self::Sync,
    ];
}

/// One deviation; [`Program`] chains them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Withhold(BTreeSet<Kind>),
    Delay(BTreeSet<Kind>, u64),
    /// Proposals reach only these nodes.
    Split(BTreeSet<NodeIndex>),
    /// Per mille: also resend a message seen earlier.
    Replay(u32),
    /// Per mille: flip one byte of the encoding; undecodable results are
    /// dropped, as a transport would.
    Corrupt(u32),
    /// Also send each own vote relabeled with another validator's ID.
    Impersonate,
    /// Send every message this many times (a resource flood, D-58).
    Flood(u32),
    /// Drop this validator's signature from the `justify` of own proposals
    /// whenever the remaining signers still reach quorum, then re-sign: an
    /// attempt to make an honest validator look inactive (D-103).
    Omit(usize),
    /// Re-sign each own commitment 2 state vote for a wrong root: a
    /// validator that lies about the state tree (D-203).
    LieTree,
}

/// A Byzantine program: steps applied left to right, with counters.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Program {
    pub steps: Vec<Step>,
    seen: VecDeque<ConsensusMsg>,
    pub stats: Stats,
}

/// What a program did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub dropped: u64,
    pub delayed: u64,
    pub replayed: u64,
    pub corrupted: u64,
    pub undecodable: u64,
    pub forged: u64,
    pub flooded: u64,
    /// Commitment 2 votes signed for a wrong root.
    pub lied: u64,
}

/// Messages a replaying node remembers.
const REPLAY_MEMORY: usize = 256;

impl Program {
    pub fn new(steps: Vec<Step>) -> Self {
        Self {
            steps,
            ..Self::default()
        }
    }

    fn remember(&mut self, msg: &ConsensusMsg) {
        if self.steps.iter().any(|s| matches!(s, Step::Replay(_))) {
            if self.seen.len() == REPLAY_MEMORY {
                self.seen.pop_front();
            }
            self.seen.push_back(msg.clone());
        }
    }

    fn apply_step(
        &mut self,
        step: &Step,
        env: &mut Env<'_>,
        to: NodeIndex,
        delay: u64,
        msg: ConsensusMsg,
    ) -> Vec<(u64, ConsensusMsg)> {
        let kind = Kind::of(&msg);
        match step {
            Step::Withhold(kinds) if kinds.contains(&kind) => {
                self.stats.dropped += 1;
                Vec::new()
            }
            Step::Delay(kinds, ms) if kinds.contains(&kind) => {
                self.stats.delayed += 1;
                vec![(delay + ms, msg)]
            }
            Step::Split(audience) if kind == Kind::Proposals && !audience.contains(&to) => {
                self.stats.dropped += 1;
                Vec::new()
            }
            Step::Replay(permille) => {
                let mut out = vec![(delay, msg)];
                if env.rng.chance(*permille)
                    && let Some(old) = env.rng.pick(self.seen.make_contiguous()).cloned()
                {
                    self.stats.replayed += 1;
                    out.push((delay, old));
                }
                out
            }
            Step::Corrupt(permille) if env.rng.chance(*permille) => {
                let mut bytes = msg.to_canonical_bytes();
                let i = usize::try_from(env.rng.below(bytes.len() as u64)).unwrap_or(0);
                let bit = 1u8 << env.rng.below(8);
                bytes[i] ^= bit;
                if let Ok(mutated) = decode_exact_with::<ConsensusMsg>(&bytes, &env.net.wire()) {
                    self.stats.corrupted += 1;
                    vec![(delay, mutated)]
                } else {
                    self.stats.undecodable += 1;
                    Vec::new()
                }
            }
            Step::Impersonate => {
                let mut out = Vec::new();
                let n = env.net.len();
                if let ConsensusMsg::Vote(vote) = &msg
                    && n > 1
                {
                    let offset = usize::try_from(env.rng.below(n as u64 - 1)).unwrap_or(0);
                    let other = (env.validator + 1 + offset) % n;
                    let mut forged = *vote;
                    forged.voter = env.net.id(other);
                    self.stats.forged += 1;
                    out.push((delay, ConsensusMsg::Vote(forged)));
                }
                out.push((delay, msg));
                out
            }
            Step::Omit(victim) => vec![(delay, omit(env, *victim, msg, &mut self.stats))],
            Step::LieTree => match msg {
                ConsensusMsg::StateVote(vote)
                    if vote.claim.commitment == sagittarius_types::COMMITMENT_TREE =>
                {
                    let mut claim = vote.claim;
                    let mut root = *claim.state_root.as_bytes();
                    root[0] ^= 1;
                    claim.state_root = sagittarius_types::Digest::new(root);
                    self.stats.lied += 1;
                    let lie = sagittarius_types::StateVote::sign(
                        env.net.signer(env.validator),
                        *env.net.context(),
                        vote.epoch,
                        claim,
                        vote.voter,
                    );
                    vec![(delay, ConsensusMsg::StateVote(lie))]
                }
                other => vec![(delay, other)],
            },
            Step::Flood(copies) => {
                let copies = (*copies).max(1);
                self.stats.flooded += u64::from(copies - 1);
                (0..copies).map(|_| (delay, msg.clone())).collect()
            }
            _ => vec![(delay, msg)],
        }
    }
}

impl Behavior for Program {
    fn outgoing(
        &mut self,
        env: &mut Env<'_>,
        to: NodeIndex,
        msg: ConsensusMsg,
    ) -> Vec<(u64, ConsensusMsg)> {
        self.remember(&msg);
        let mut current = vec![(0, msg)];
        let steps = self.steps.clone();
        for step in &steps {
            current = current
                .into_iter()
                .flat_map(|(delay, msg)| self.apply_step(step, env, to, delay, msg))
                .collect();
        }
        current
    }

    fn incoming(&mut self, msg: &ConsensusMsg) {
        self.remember(msg);
    }
}

fn kinds(list: &str) -> Result<BTreeSet<Kind>, String> {
    list.split(',').map(Kind::parse).collect()
}

fn permille(word: &str, value: &str) -> Result<u32, String> {
    value
        .parse()
        .ok()
        .filter(|p| *p <= 1000)
        .ok_or_else(|| format!("bad {word} `{value}`"))
}

impl std::str::FromStr for Program {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let mut steps = Vec::new();
        for word in s.split_whitespace() {
            let (key, value) = word.split_once('=').unwrap_or((word, ""));
            steps.push(match key {
                "silent" => Step::Withhold(Kind::ALL.into_iter().collect()),
                "withhold" => Step::Withhold(kinds(value)?),
                "delay" => {
                    let (list, ms) = value
                        .split_once(':')
                        .ok_or_else(|| format!("delay needs kinds:ms, got `{value}`"))?;
                    let ms = ms.parse().map_err(|_| format!("bad delay `{ms}`"))?;
                    Step::Delay(kinds(list)?, ms)
                }
                "split" => Step::Split(
                    value
                        .split(',')
                        .map(|n| n.parse().map_err(|_| format!("bad node `{n}`")))
                        .collect::<Result<_, _>>()?,
                ),
                "replay" => Step::Replay(permille(key, value)?),
                "corrupt" => Step::Corrupt(permille(key, value)?),
                "impersonate" => Step::Impersonate,
                "omit" => Step::Omit(value.parse().map_err(|_| format!("bad omit `{value}`"))?),
                "lie-tree" => Step::LieTree,
                "flood" => Step::Flood(
                    value
                        .parse()
                        .ok()
                        .filter(|n| (1..=10_000).contains(n))
                        .ok_or_else(|| format!("bad flood `{value}`"))?,
                ),
                _ => return Err(format!("unknown behavior `{word}`")),
            });
        }
        if steps.is_empty() {
            return Err("empty program".into());
        }
        Ok(Self::new(steps))
    }
}

/// [`Step::Omit`] on one message.
fn omit(env: &Env<'_>, victim: usize, msg: ConsensusMsg, stats: &mut Stats) -> ConsensusMsg {
    let ConsensusMsg::Proposal(proposal) = &msg else {
        return msg;
    };
    let ParentCertificate::Quorum(qc) = &proposal.block.header.justify else {
        return msg;
    };
    if !qc.signers.contains(victim) {
        return msg;
    }
    let net = env.net;
    let set = net.set();
    let power: u128 = qc
        .signers
        .iter()
        .filter(|&i| i != victim)
        .map(|i| u128::from(net.power(i)))
        .sum();
    if power < set.quorum() {
        return msg;
    }
    let CertificateProof::Individual(signatures) = &qc.proof;
    let kept: Vec<_> = qc
        .signers
        .iter()
        .zip(signatures)
        .filter(|(i, _)| *i != victim)
        .map(|(_, sig)| *sig)
        .collect();
    let Ok(signers) =
        SignerBitmap::from_indices(qc.signers.iter().filter(|&i| i != victim), set.len())
    else {
        return msg;
    };
    let mut block = proposal.block.clone();
    block.header.justify = ParentCertificate::Quorum(QuorumCertificate {
        signers,
        proof: CertificateProof::Individual(kept),
        ..qc.clone()
    });
    stats.forged += 1;
    ConsensusMsg::Proposal(Box::new(Proposal::sign(
        block,
        proposal.entry_tc.clone(),
        net.signer(env.validator),
        &Blake3Hasher,
        net.context(),
    )))
}

impl fmt::Display for Program {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let join =
            |kinds: &BTreeSet<Kind>| kinds.iter().map(|k| k.name()).collect::<Vec<_>>().join(",");
        let words: Vec<String> = self
            .steps
            .iter()
            .map(|step| match step {
                Step::Withhold(k) if k.len() == Kind::ALL.len() => "silent".to_string(),
                Step::Withhold(k) => format!("withhold={}", join(k)),
                Step::Delay(k, ms) => format!("delay={}:{ms}", join(k)),
                Step::Split(nodes) => format!(
                    "split={}",
                    nodes
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(",")
                ),
                Step::Replay(p) => format!("replay={p}"),
                Step::Corrupt(p) => format!("corrupt={p}"),
                Step::Impersonate => "impersonate".to_string(),
                Step::Flood(n) => format!("flood={n}"),
                Step::Omit(v) => format!("omit={v}"),
                Step::LieTree => "lie-tree".to_string(),
            })
            .collect();
        f.write_str(&words.join(" "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_round_trip_through_text() {
        for text in [
            "silent",
            "withhold=proposals,votes",
            "delay=proposals,newviews:300 replay=200",
            "split=1,2 corrupt=100 impersonate",
            "flood=50",
            "omit=3",
            "lie-tree",
        ] {
            let p: Program = text.parse().unwrap();
            assert_eq!(p.to_string(), text);
        }
        for bad in [
            "",
            "shout",
            "withhold=gossip",
            "delay=votes",
            "delay=votes:x",
            "replay=1001",
            "split=a",
            "flood=0",
        ] {
            assert!(bad.parse::<Program>().is_err(), "{bad}");
        }
    }

    #[test]
    fn twins_share_a_key_and_mark_it_byzantine() {
        let roles = Roles::honest(4).twin(1).byzantine(3);
        assert_eq!(roles.layout, [0, 1, 2, 3, 1]);
        assert_eq!(roles.nodes_of(1).collect::<Vec<_>>(), [1, 4]);
        assert!(roles.is_byzantine(1) && roles.is_byzantine(3));
        assert!(!roles.is_byzantine(0));
    }
}
