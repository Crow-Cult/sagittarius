//! A deterministic in-memory cluster that carries out the reducer's effects:
//! virtual time, a network with optional duplication and jitter, encoded
//! safety journals, real signers, finality storage, and crash/restart.
//! Everything a node ever signed is kept, across incarnations.

#![allow(dead_code, unreachable_pub)]

use std::collections::{BTreeMap, BTreeSet};

use sagittarius_consensus::{ConsensusState, Effect, Engine, Input, TreeLimits};
use sagittarius_crypto::{Blake3Hasher, Ed25519Verifier};
use sagittarius_pacemaker::LeaderSchedule;
use sagittarius_safety::{Authorization, SafetyConfig, SafetyRecord, SafetyRules};
use sagittarius_testkit::TestNetwork;
use sagittarius_testkit::mocks::MemoryJournal;
use sagittarius_types::{
    BlockValidator, ConsensusMsg, Millis, ParentRef, Payload, RequestId, Round, SafetyJournal,
    SyncKind, SyncRequest, TimerId, ValidatedBlock, ValidatorId,
};

pub type Validator<'a> = BlockValidator<Blake3Hasher, Ed25519Verifier>;

/// The genesis stake-weighted schedule (D-13), as the runtime supplies it.
#[derive(Clone, Copy)]
pub struct Leaders<'a>(pub &'a TestNetwork);

impl LeaderSchedule for Leaders<'_> {
    fn leader(&self, view: Round) -> ValidatorId {
        self.0.id(self.0.leader_index(view))
    }

    fn leader_among(&self, view: Round, eligible: &[bool]) -> Option<ValidatorId> {
        self.0
            .genesis()
            .leader_among(view, eligible)
            .map(sagittarius_types::Validator::id)
    }
}

#[derive(Clone, Debug, Default)]
pub struct NetConfig {
    /// One-way delay between any two nodes, in ms.
    pub delay_ms: u64,
    /// Deliver every message twice, the copy 3 ms later.
    pub duplicate: bool,
    /// Seed for per-message extra delay in `0..jitter_ms`; reorders messages.
    pub jitter: Option<(u64, u64)>,
}

/// Work the runtime does for a node, each step taking 1 ms of virtual time so
/// a crash can fall between any two of them.
#[derive(Clone, Debug)]
enum Op {
    /// Deliver an input to the reducer.
    Input(Input),
    /// Append to the journal; the acknowledgment follows 1 ms later.
    JournalWrite {
        intent: sagittarius_types::IntentId,
        record: Box<SafetyRecord>,
    },
    /// Produce the signature; it is delivered 1 ms later.
    Sign(sagittarius_safety::DurableIntent),
    /// Hand a message to the network.
    Outbox { to: Vec<usize>, msg: ConsensusMsg },
}

/// Which stage of the signing path an in-flight runtime step belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    /// Authorized; the record is not written yet.
    BeforePersist,
    /// Written; the acknowledgment has not reached the reducer.
    PersistedNotAcknowledged,
    /// Acknowledged; the signer has not signed yet.
    AcknowledgedNotSigned,
    /// Signed; the signature has not reached the reducer.
    SignedNotDelivered,
    /// Released by the reducer; not yet handed to the network.
    ReleasedNotSent,
}

struct Event {
    node: usize,
    incarnation: u64,
    op: Op,
}

pub struct Node {
    pub id: ValidatorId,
    pub state: Option<ConsensusState>,
    pub incarnation: u64,
    pub journal: MemoryJournal<Vec<u8>>,
    /// Committed blocks applied, in height order (the finality store too).
    pub ledger: Vec<ValidatedBlock>,
    /// Every statement this validator ever signed, across incarnations.
    pub signed: Vec<Authorization>,
    /// Every effect, with the time it was emitted.
    pub log: Vec<(u64, Effect)>,
    pub halted: bool,
    /// Drops every input: a crashed-for-good or mute validator.
    pub silent: bool,
    timers: BTreeMap<TimerId, (u64, u64)>,
}

pub struct Cluster<'a> {
    pub net: &'a TestNetwork,
    pub engine: Engine<Blake3Hasher, Ed25519Verifier, Leaders<'a>>,
    pub validator: &'a Validator<'a>,
    pub nodes: Vec<Node>,
    pub config: NetConfig,
    pub now: u64,
    seq: u64,
    queue: BTreeMap<(u64, u64), Event>,
    rng: u64,
}

impl<'a> Cluster<'a> {
    pub fn new(
        net: &'a TestNetwork,
        validator: &'a Validator<'a>,
        leaders: &'a Leaders<'a>,
        config: NetConfig,
    ) -> Self {
        let rng = config.jitter.map_or(0, |(seed, _)| seed);
        let mut cluster = Self {
            net,
            engine: Engine::new(validator, *leaders),
            validator,
            nodes: Vec::new(),
            config,
            now: 0,
            seq: 0,
            queue: BTreeMap::new(),
            rng,
        };
        for i in 0..net.len() {
            cluster.nodes.push(Node {
                id: net.id(i),
                state: None,
                incarnation: 0,
                journal: MemoryJournal::new(),
                ledger: Vec::new(),
                signed: Vec::new(),
                log: Vec::new(),
                halted: false,
                silent: false,
                timers: BTreeMap::new(),
            });
            cluster.boot(i);
        }
        cluster
    }

    fn boot(&mut self, i: usize) {
        let net = self.net;
        let certs = net.cert_verifier();
        let records: Vec<_> = self.nodes[i]
            .journal
            .recover()
            .unwrap()
            .into_iter()
            .map(|(s, b)| (s, SafetyRecord::from_bytes(&b).unwrap()))
            .collect();
        let config = SafetyConfig::new(*net.context(), net.set(), net.id(i)).unwrap();
        let recovered = SafetyRules::recover(config, &certs, &records).expect("journal recovers");
        let committed = self.nodes[i]
            .ledger
            .last()
            .map_or_else(|| net.genesis_parent(), ValidatedBlock::as_parent);
        let ledger = &self.nodes[i].ledger;
        let window = usize::try_from(sagittarius_consensus::WINDOW).unwrap();
        let recent = &ledger[ledger.len().saturating_sub(window)..];
        let state = ConsensusState::new(
            recovered,
            net.genesis().genesis_id(),
            committed,
            *net.genesis().timing(),
            TreeLimits::for_protocol(net.genesis().limits()),
        )
        .unwrap()
        .with_recent_chain(recent);
        let node = &mut self.nodes[i];
        node.state = Some(state);
        node.incarnation += 1;
        node.timers.clear();
        self.push(0, i, Input::Start);
    }

    /// Runtime steps in flight for node `i`'s current incarnation.
    pub fn stages(&self, i: usize) -> BTreeSet<Stage> {
        let node = &self.nodes[i];
        self.queue
            .values()
            .filter(|e| e.node == i && e.incarnation == node.incarnation)
            .filter_map(|e| match &e.op {
                Op::JournalWrite { .. } => Some(Stage::BeforePersist),
                Op::Input(Input::SafetyPersisted(..)) => Some(Stage::PersistedNotAcknowledged),
                Op::Sign(_) => Some(Stage::AcknowledgedNotSigned),
                Op::Input(Input::SignatureReady(..)) => Some(Stage::SignedNotDelivered),
                Op::Outbox { .. } => Some(Stage::ReleasedNotSent),
                Op::Input(_) => None,
            })
            .collect()
    }

    pub fn index_of(&self, id: &ValidatorId) -> usize {
        self.nodes.iter().position(|n| n.id == *id).unwrap()
    }

    fn push(&mut self, delay: u64, node: usize, input: Input) -> (u64, u64) {
        self.push_op(delay, node, Op::Input(input))
    }

    fn push_op(&mut self, delay: u64, node: usize, op: Op) -> (u64, u64) {
        let key = (self.now + delay, self.seq);
        self.seq += 1;
        let incarnation = self.nodes[node].incarnation;
        self.queue.insert(
            key,
            Event {
                node,
                incarnation,
                op,
            },
        );
        key
    }

    fn jitter(&mut self) -> u64 {
        let Some((_, range)) = self.config.jitter else {
            return 0;
        };
        // xorshift64*: deterministic, seeded by the test.
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        self.rng.wrapping_mul(0x2545_f491_4f6c_dd1d) % range.max(1)
    }

    fn send(&mut self, from: usize, to: usize, msg: ConsensusMsg) {
        let delay = self.config.delay_ms + self.jitter();
        let input = Input::Message {
            from: self.nodes[from].id,
            msg: msg.clone(),
            now: Millis::new(self.now + delay),
        };
        self.push(delay, to, input);
        if self.config.duplicate {
            let input = Input::Message {
                from: self.nodes[from].id,
                msg,
                now: Millis::new(self.now + delay + 3),
            };
            self.push(delay + 3, to, input);
        }
    }

    /// Delivers events until `until` ms or the queue empties.
    pub fn run_until(&mut self, until: u64) {
        while let Some((&key, _)) = self.queue.first_key_value() {
            if key.0 > until {
                break;
            }
            let event = self.queue.remove(&key).unwrap();
            self.now = key.0;
            self.deliver(event);
        }
        self.now = self.now.max(until);
    }

    /// Runs until every live node has applied `height` blocks, or `limit` ms.
    pub fn run_to_height(&mut self, height: usize, limit: u64) -> bool {
        while self.now < limit {
            let target = (self.now + 50).min(limit);
            self.run_until(target);
            if self
                .nodes
                .iter()
                .filter(|n| !n.silent)
                .all(|n| n.ledger.len() >= height)
            {
                return true;
            }
        }
        false
    }

    fn deliver(&mut self, event: Event) {
        let i = event.node;
        let node = &self.nodes[i];
        if node.silent || node.incarnation != event.incarnation {
            return;
        }
        let input = match event.op {
            Op::Input(input) => input,
            Op::JournalWrite { intent, record } => {
                let input = match self.nodes[i].journal.append(record.to_bytes()) {
                    Ok(sequence) => Input::SafetyPersisted(intent, sequence),
                    Err(_) => Input::SafetyPersistFailed(intent),
                };
                self.push(1, i, input);
                return;
            }
            Op::Sign(durable) => {
                let signature = durable.sign_with(self.net.signer(i));
                self.nodes[i].signed.push(*durable.authorization());
                self.push(1, i, Input::SignatureReady(durable.id(), signature));
                return;
            }
            Op::Outbox { to, msg } => {
                for j in to {
                    self.send(i, j, msg.clone());
                }
                return;
            }
        };
        if let Input::TimerExpired(timer) = &input {
            self.nodes[i].timers.remove(timer);
        }
        let Some(mut state) = self.nodes[i].state.take() else {
            return;
        };
        let effects = self.engine.step(&mut state, input);
        self.nodes[i].state = Some(state);
        for effect in effects {
            self.nodes[i].log.push((self.now, effect.clone()));
            self.apply(i, effect);
        }
    }

    fn apply(&mut self, i: usize, effect: Effect) {
        match effect {
            Effect::Send { to, msg } => {
                let j = self.index_of(&to);
                self.push_op(1, i, Op::Outbox { to: vec![j], msg });
            }
            Effect::Broadcast(msg) => {
                let to = (0..self.nodes.len()).filter(|&j| j != i).collect();
                self.push_op(1, i, Op::Outbox { to, msg });
            }
            Effect::FetchAncestors {
                fetch,
                block_id,
                max,
            } => {
                // Ask the next node round the ring.
                let j = (i + 1 + usize::try_from(fetch.get()).unwrap() % (self.nodes.len() - 1))
                    % self.nodes.len();
                let request = SyncRequest {
                    request_id: RequestId::new(fetch.get()),
                    kind: SyncKind::Ancestors { block_id, max },
                };
                self.send(i, j, ConsensusMsg::SyncRequest(request));
            }
            Effect::RequestBatch { request, .. } => {
                let tx = format!("tx {i}/{request}").into_bytes();
                let payload = Payload::new(vec![tx])
                    .validate(self.net.genesis().limits())
                    .unwrap();
                let now = Millis::new(self.now + 1);
                self.push(1, i, Input::BatchReady(request, payload, now));
            }
            Effect::ArmTimer { timer, duration_ms } => {
                let key = self.push(duration_ms, i, Input::TimerExpired(timer));
                self.nodes[i].timers.insert(timer, key);
            }
            Effect::CancelTimer(timer) => {
                if let Some(key) = self.nodes[i].timers.remove(&timer) {
                    self.queue.remove(&key);
                }
            }
            Effect::PersistSafety { intent, record } => {
                self.push_op(
                    1,
                    i,
                    Op::JournalWrite {
                        intent,
                        record: Box::new(record),
                    },
                );
            }
            Effect::SignAuthorized(durable) => {
                self.push_op(1, i, Op::Sign(durable));
            }
            Effect::PersistFinality { commit, record } => {
                assert!(!record.blocks.is_empty());
                self.push(1, i, Input::FinalityPersisted(commit));
            }
            Effect::ApplyCommitted { blocks, .. } => {
                let ledger = &mut self.nodes[i].ledger;
                for block in blocks {
                    let expected_parent = ledger
                        .last()
                        .map_or(self.net.genesis().genesis_id(), ValidatedBlock::id);
                    assert_eq!(
                        block.header().parent_id,
                        expected_parent,
                        "node {i} applied a block that does not extend its ledger"
                    );
                    assert_eq!(
                        block.height().get(),
                        ledger.len() as u64 + 1,
                        "double apply"
                    );
                    ledger.push(block);
                }
            }
            Effect::Halted(_) => self.nodes[i].halted = true,
            // Committed-range sync needs a block store, and version 0
            // networks have no epochs; `sagittarius-sim` exercises both
            // (D-60, D-165).
            Effect::FetchCommitted { .. }
            | Effect::ServeCommitted { .. }
            | Effect::EpochClosed { .. } => {}
        }
    }

    /// Stops a node: in-memory state and every in-flight event for it are
    /// lost; its journal keeps the durable records.
    pub fn crash(&mut self, i: usize) {
        let node = &mut self.nodes[i];
        node.state = None;
        node.journal = node.journal.restart();
        node.incarnation += 1;
        node.timers.clear();
    }

    pub fn restart(&mut self, i: usize) {
        self.boot(i);
    }

    /// Committed histories of all nodes are prefixes of one another.
    pub fn assert_prefix_compatible(&self) {
        for a in &self.nodes {
            for b in &self.nodes {
                let n = a.ledger.len().min(b.ledger.len());
                for h in 0..n {
                    assert_eq!(
                        a.ledger[h].id(),
                        b.ledger[h].id(),
                        "fork at height {}",
                        h + 1
                    );
                }
            }
        }
    }

    /// No node ever signed two votes in one view, two proposals in one round,
    /// or a vote after a timeout for the same view.
    pub fn assert_no_double_signing(&self) {
        for (i, node) in self.nodes.iter().enumerate() {
            let mut votes = BTreeMap::new();
            let mut proposals = BTreeMap::new();
            for authorization in &node.signed {
                match authorization {
                    Authorization::Vote(s) => {
                        let previous = votes.insert(s.view, s.block_id);
                        assert!(
                            previous.is_none_or(|b| b == s.block_id),
                            "node {i} signed two votes in view {}",
                            s.view
                        );
                    }
                    Authorization::Proposal(s) => {
                        let previous = proposals.insert(s.round, s.block_id);
                        assert!(
                            previous.is_none_or(|b| b == s.block_id),
                            "node {i} signed two proposals in round {}",
                            s.round
                        );
                    }
                    _ => {}
                }
            }
        }
    }

    pub fn min_height(&self) -> usize {
        self.nodes
            .iter()
            .filter(|n| !n.silent)
            .map(|n| n.ledger.len())
            .min()
            .unwrap_or(0)
    }

    pub fn timeouts_signed(&self) -> usize {
        self.nodes
            .iter()
            .flat_map(|n| &n.signed)
            .filter(|a| matches!(a, Authorization::Timeout(_)))
            .count()
    }

    /// Distinct heights at which some node's ledger has a block.
    pub fn committed_views(&self) -> BTreeSet<u64> {
        self.nodes
            .iter()
            .flat_map(|n| n.ledger.iter().map(|b| b.round().get()))
            .collect()
    }

    pub fn root(&self, i: usize) -> ParentRef {
        self.nodes[i].state.as_ref().unwrap().committed()
    }
}
