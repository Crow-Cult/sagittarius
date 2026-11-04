//! One validator: the M2 reducer plus a deterministic runtime (journal,
//! signer, block store, transaction queue). Each runtime step takes 1 ms of
//! virtual time, so a crash can land between any two of them.
//!
//! Crashes are fail-stop at durable boundaries (D-57): the journal keeps
//! acknowledged records, the block store keeps the finalized chain, and the
//! applied ledger survives; the transaction queue and everything in flight
//! is lost. A restart re-roots the tree at the store's finalized tip and
//! re-applies any finalized blocks the ledger had not applied yet.

use std::collections::{BTreeMap, BTreeSet};

use sagittarius_consensus::{ConsensusState, Effect, Engine, FinalityRecord, Input, TreeLimits};
use sagittarius_crypto::{Blake3Hasher, Ed25519Verifier};
use sagittarius_pacemaker::LeaderSchedule;
use sagittarius_safety::{Authorization, DurableIntent, SafetyConfig, SafetyRecord, SafetyRules};
use sagittarius_testkit::TestNetwork;
use sagittarius_testkit::mocks::{JournalFault, MemoryBlockStore, MemoryJournal};
use sagittarius_types::{
    BlockId, BlockStore, BlockValidator, CommitId, ConsensusMsg, Height, IntentId, Payload,
    ProtocolLimits, RequestId, Round, SafetyJournal, SyncKind, SyncRequest, TimerId, Timing,
    ValidatedBlock, ValidatorId,
};

use crate::cluster::Cluster;
use crate::network::Network;
use crate::node::{Ctx, NodeEvent, NodeIndex, SimNode, TimerHandle};
use crate::queue::BoundedQueue;

use super::clients::TxKind;

/// Transactions each node's queue holds by default (D-58).
pub const DEFAULT_TX_QUEUE: usize = 4096;

/// The genesis stake-weighted schedule (D-13), as a runtime supplies it.
pub struct Leaders<'a>(pub &'a TestNetwork);

impl LeaderSchedule for Leaders<'_> {
    fn leader(&self, view: Round) -> ValidatorId {
        self.0.id(self.0.leader_index(view))
    }
}

type Validator<'a> = BlockValidator<'a, Blake3Hasher, Ed25519Verifier>;
type Eng<'a> = Engine<'a, Blake3Hasher, Ed25519Verifier, Leaders<'a>>;

/// Owns the test network (keys, genesis); [`Setup::parts`] borrows it for the
/// validator, leader schedule, and engine that nodes share.
pub struct Setup {
    pub net: TestNetwork,
    /// Capacity of each node's transaction queue.
    pub tx_queue: usize,
}

/// The shared, borrowed collaborators of every node in one simulation.
pub struct Parts<'a> {
    pub net: &'a TestNetwork,
    validator: Box<Validator<'a>>,
    leaders: Box<Leaders<'a>>,
    tx_queue: usize,
}

impl Setup {
    pub fn new(powers: &[u64]) -> Self {
        Self {
            net: TestNetwork::new(powers),
            tx_queue: DEFAULT_TX_QUEUE,
        }
    }

    /// Validators with `powers` and genesis `timing` (D-31 limits).
    pub fn with_timing(powers: &[u64], timing: Timing) -> Self {
        Self {
            net: TestNetwork::with_params(powers, timing, ProtocolLimits::DEFAULT),
            tx_queue: DEFAULT_TX_QUEUE,
        }
    }

    pub fn parts(&self) -> Parts<'_> {
        Parts {
            net: &self.net,
            validator: Box::new(self.net.block_validator()),
            leaders: Box::new(Leaders(&self.net)),
            tx_queue: self.tx_queue,
        }
    }
}

impl<'a> Parts<'a> {
    pub fn engine(&self) -> Eng<'_> {
        Engine::new(&self.validator, &self.leaders)
    }

    /// One node per validator, in canonical order, all down until started.
    pub fn cluster<Net: Network<ConsensusMsg>>(
        &'a self,
        network: Net,
        seed: u64,
    ) -> Cluster<ConsensusNode<'a>, Net> {
        let nodes = (0..self.net.len())
            .map(|i| ConsensusNode::new(self, i))
            .collect();
        Cluster::new(nodes, network, seed)
    }
}

/// Something that broke an invariant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Violation {
    /// A node applied a block that does not extend its own ledger by one.
    BadApply { node: usize, height: u64 },
    /// Two nodes finalized different blocks at one height.
    Fork { height: usize, a: usize, b: usize },
    /// A validator signed two votes in a view or two proposals in a round.
    DoubleSign {
        validator: usize,
        kind: &'static str,
        view: u64,
    },
    /// The block store refused a finality batch, or disagrees with the ledger.
    BadFinality { node: usize, detail: String },
    /// An honest sender's lane overflowed after GST (D-58).
    Overflow { node: usize, count: u64, last: u64 },
    /// The scenario's progress target was not reached in time.
    NoProgress { wanted: usize, heights: Vec<usize> },
}

/// Runtime steps the node schedules for itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Local {
    Input(Input),
    JournalWrite {
        intent: IntentId,
        record: Box<SafetyRecord>,
    },
    Sign(DurableIntent),
    Outbox {
        to: Vec<NodeIndex>,
        msg: Box<ConsensusMsg>,
    },
    /// Write a finality batch to the block store.
    FinalityWrite {
        commit: CommitId,
        record: Box<FinalityRecord>,
    },
    /// A client's encoded transaction (an external event, D-53).
    Submit {
        client: usize,
        kind: TxKind,
        tx: Vec<u8>,
    },
}

pub struct ConsensusNode<'a> {
    parts: &'a Parts<'a>,
    /// Canonical validator index (its key).
    pub validator: usize,
    state: Option<ConsensusState>,
    journal: MemoryJournal<Vec<u8>>,
    /// Durable finalized chain (D-57).
    pub store: MemoryBlockStore,
    /// Applied blocks, in height order: what execution has seen.
    pub ledger: Vec<ValidatedBlock>,
    /// Blocks re-applied from the store at restarts.
    pub replayed: u64,
    /// Pending client transactions; volatile.
    pub queue: BoundedQueue<Vec<u8>>,
    /// Submissions refused because the queue was full, per client (D-58).
    pub rejected: BTreeMap<usize, u64>,
    /// Every statement this validator signed, across incarnations.
    pub signed: Vec<Authorization>,
    pub halted: bool,
    pub violations: Vec<Violation>,
    timers: BTreeMap<TimerId, TimerHandle>,
}

impl<'a> ConsensusNode<'a> {
    fn new(parts: &'a Parts<'a>, validator: usize) -> Self {
        Self {
            parts,
            validator,
            state: None,
            journal: MemoryJournal::new(),
            store: MemoryBlockStore::new(parts.net.genesis().genesis_id()),
            ledger: Vec::new(),
            replayed: 0,
            queue: BoundedQueue::new(parts.tx_queue),
            rejected: BTreeMap::new(),
            signed: Vec::new(),
            halted: false,
            violations: Vec::new(),
            timers: BTreeMap::new(),
        }
    }

    pub fn state(&self) -> Option<&ConsensusState> {
        self.state.as_ref()
    }

    /// Arms a one-shot fault for this node's next journal append (D-57).
    pub fn inject_journal_fault(&mut self, fault: JournalFault) {
        self.journal.inject(fault);
    }

    /// Transactions in the applied ledger.
    pub fn applied_txs(&self) -> usize {
        self.ledger
            .iter()
            .map(|b| b.payload().transactions().len())
            .sum()
    }

    fn bad_finality(&mut self, detail: String) {
        self.violations.push(Violation::BadFinality {
            node: self.validator,
            detail,
        });
    }

    /// Writes one finality batch: blocks, the tip's QC, then the atomic
    /// finalize. Returns whether it became durable.
    fn write_finality(&mut self, commit: CommitId, record: &FinalityRecord) -> bool {
        let ids: Vec<BlockId> = record.blocks.iter().map(ValidatedBlock::id).collect();
        let result = record
            .blocks
            .iter()
            .try_for_each(|b| self.store.insert_validated(b.clone()))
            .and_then(|()| self.store.index_qc(record.tip_qc.clone()))
            .and_then(|()| self.store.finalize(commit, &ids));
        match result {
            Ok(()) => true,
            Err(e) => {
                self.bad_finality(format!("finalize {commit:?}: {e}"));
                false
            }
        }
    }

    /// Re-applies finalized blocks the ledger is missing (a crash between
    /// finality and execution), and returns the tip to root the tree at.
    fn recover_from_store(&mut self) -> Option<sagittarius_types::ParentRef> {
        let net = self.parts.net;
        let (tip, tip_id) = self.store.finalized_tip().ok()?;
        while (self.ledger.len() as u64) < tip.get() {
            let height = Height::new(self.ledger.len() as u64 + 1);
            let block = self
                .store
                .finalized_at(height)
                .ok()
                .flatten()
                .and_then(|id| self.store.get(&id).ok().flatten());
            let Some(block) = block else {
                self.bad_finality(format!("store has no block at {height}"));
                return None;
            };
            self.ledger.push(block);
            self.replayed += 1;
        }
        if let Some(last) = self.ledger.last()
            && self.store.finalized_at(last.height()).ok().flatten() != Some(last.id())
        {
            self.bad_finality("ledger and store disagree".into());
        }
        if tip == Height::ZERO {
            Some(net.genesis_parent())
        } else {
            self.store
                .get(&tip_id)
                .ok()
                .flatten()
                .map(|b| b.as_parent())
        }
    }

    fn step(&mut self, ctx: &mut Ctx<'_, ConsensusMsg, Local>, input: Input) {
        let Some(state) = self.state.as_mut() else {
            return;
        };
        let engine = self.parts.engine();
        for effect in engine.step(state, input) {
            self.apply(ctx, effect);
        }
    }

    fn index_of(&self, id: &ValidatorId) -> Option<NodeIndex> {
        self.parts.net.set().index_of(id)
    }

    fn apply(&mut self, ctx: &mut Ctx<'_, ConsensusMsg, Local>, effect: Effect) {
        match effect {
            Effect::Send { to, msg } => {
                if let Some(j) = self.index_of(&to) {
                    ctx.schedule(
                        1,
                        Local::Outbox {
                            to: vec![j],
                            msg: Box::new(msg),
                        },
                    );
                }
            }
            Effect::Broadcast(msg) => {
                let me = ctx.me();
                let to = (0..ctx.nodes()).filter(|&j| j != me).collect();
                ctx.schedule(
                    1,
                    Local::Outbox {
                        to,
                        msg: Box::new(msg),
                    },
                );
            }
            Effect::FetchAncestors {
                fetch,
                block_id,
                max,
            } => {
                let n = ctx.nodes();
                let offset = usize::try_from(fetch.get()).unwrap_or(0) % (n - 1).max(1);
                let peer = (ctx.me() + 1 + offset) % n;
                let request = SyncRequest {
                    request_id: RequestId::new(fetch.get()),
                    kind: SyncKind::Ancestors { block_id, max },
                };
                ctx.schedule(
                    1,
                    Local::Outbox {
                        to: vec![peer],
                        msg: Box::new(ConsensusMsg::SyncRequest(request)),
                    },
                );
            }
            Effect::RequestBatch {
                request,
                max_txs,
                max_bytes,
            } => self.reap_batch(ctx, request, max_txs, max_bytes),
            Effect::ArmTimer { timer, duration_ms } => {
                let handle = ctx.schedule(duration_ms, Local::Input(Input::TimerExpired(timer)));
                self.timers.insert(timer, handle);
            }
            Effect::CancelTimer(timer) => {
                if let Some(handle) = self.timers.remove(&timer) {
                    ctx.cancel(handle);
                }
            }
            Effect::PersistSafety { intent, record } => {
                ctx.schedule(
                    1,
                    Local::JournalWrite {
                        intent,
                        record: Box::new(record),
                    },
                );
            }
            Effect::SignAuthorized(durable) => {
                ctx.schedule(1, Local::Sign(durable));
            }
            Effect::PersistFinality { commit, record } => {
                ctx.schedule(
                    1,
                    Local::FinalityWrite {
                        commit,
                        record: Box::new(record),
                    },
                );
            }
            Effect::ApplyCommitted { blocks, .. } => self.apply_blocks(blocks),
            Effect::Halted(_) => self.halted = true,
        }
    }

    /// D-53: answers `RequestBatch` from the queue front, within the
    /// reducer's limits.
    fn reap_batch(
        &mut self,
        ctx: &mut Ctx<'_, ConsensusMsg, Local>,
        request: RequestId,
        max_txs: u32,
        max_bytes: u32,
    ) {
        let limits = self.parts.net.genesis().limits();
        let txs = self.queue.reap(
            usize::try_from(max_txs).unwrap_or(usize::MAX),
            usize::try_from(max_bytes).unwrap_or(usize::MAX),
            Vec::len,
        );
        let payload = Payload::new(txs)
            .validate(limits)
            .or_else(|_| Payload::new(Vec::new()).validate(limits));
        if let Ok(payload) = payload {
            ctx.schedule(1, Local::Input(Input::BatchReady(request, payload)));
        }
    }

    /// Execution: each block must extend the ledger by one.
    fn apply_blocks(&mut self, blocks: Vec<ValidatedBlock>) {
        let genesis = self.parts.net.genesis().genesis_id();
        for block in blocks {
            let expected_parent = self.ledger.last().map_or(genesis, ValidatedBlock::id);
            let height = block.height().get();
            if block.header().parent_id != expected_parent || height != self.ledger.len() as u64 + 1
            {
                self.violations.push(Violation::BadApply {
                    node: self.validator,
                    height,
                });
                continue;
            }
            self.ledger.push(block);
        }
    }
}

impl SimNode for ConsensusNode<'_> {
    type Msg = ConsensusMsg;
    type Local = Local;

    fn handle(
        &mut self,
        ctx: &mut Ctx<'_, ConsensusMsg, Local>,
        event: NodeEvent<ConsensusMsg, Local>,
    ) {
        let net = self.parts.net;
        match event {
            NodeEvent::Message { from, msg } => {
                let input = Input::Message {
                    from: net.id(from),
                    msg,
                };
                self.step(ctx, input);
            }
            NodeEvent::Local(Local::Input(input)) => {
                if let Input::TimerExpired(timer) = &input {
                    self.timers.remove(timer);
                }
                self.step(ctx, input);
            }
            NodeEvent::Local(Local::JournalWrite { intent, record }) => {
                let input = match self.journal.append(record.to_bytes()) {
                    Ok(sequence) => Input::SafetyPersisted(intent, sequence),
                    Err(_) => Input::SafetyPersistFailed(intent),
                };
                ctx.schedule(1, Local::Input(input));
            }
            NodeEvent::Local(Local::Sign(durable)) => {
                let signature = durable.sign_with(net.signer(self.validator));
                self.signed.push(*durable.authorization());
                ctx.record(durable.authorization());
                ctx.schedule(
                    1,
                    Local::Input(Input::SignatureReady(durable.id(), signature)),
                );
            }
            NodeEvent::Local(Local::Outbox { to, msg }) => {
                for j in to {
                    ctx.send(j, (*msg).clone());
                }
            }
            NodeEvent::Local(Local::FinalityWrite { commit, record }) => {
                if self.write_finality(commit, &record) {
                    ctx.schedule(1, Local::Input(Input::FinalityPersisted(commit)));
                }
            }
            NodeEvent::Local(Local::Submit { client, tx, .. }) => {
                if self.queue.push(tx).is_err() {
                    *self.rejected.entry(client).or_default() += 1;
                }
            }
        }
    }

    fn crash(&mut self) {
        self.state = None;
        self.journal = self.journal.restart();
        self.timers.clear();
        self.queue.clear();
    }

    fn start(&mut self, ctx: &mut Ctx<'_, ConsensusMsg, Local>) {
        let net = self.parts.net;
        let certs = net.cert_verifier();
        let records: Vec<_> = self
            .journal
            .recover()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(s, b)| SafetyRecord::from_bytes(&b).ok().map(|r| (s, r)))
            .collect();
        let Ok(config) = SafetyConfig::new(*net.context(), net.set(), net.id(self.validator))
        else {
            return;
        };
        let Ok(recovered) = SafetyRules::recover(config, &certs, &records) else {
            return;
        };
        let Some(committed) = self.recover_from_store() else {
            return;
        };
        self.state = ConsensusState::new(
            recovered,
            net.genesis().genesis_id(),
            committed,
            *net.genesis().timing(),
            TreeLimits::for_protocol(net.genesis().limits()),
        )
        .ok();
        self.timers.clear();
        self.step(ctx, Input::Start);
    }
}

/// Pairs of nodes whose ledgers disagree at some height.
pub(crate) fn prefix_violations(nodes: &[&ConsensusNode<'_>]) -> Vec<Violation> {
    let mut out = Vec::new();
    for (a, x) in nodes.iter().enumerate() {
        for (b, y) in nodes.iter().enumerate().skip(a + 1) {
            let n = x.ledger.len().min(y.ledger.len());
            if let Some(h) = (0..n).find(|&h| x.ledger[h].id() != y.ledger[h].id()) {
                out.push(Violation::Fork {
                    height: h + 1,
                    a,
                    b,
                });
            }
        }
    }
    out
}

/// Validators that signed two votes in a view or two proposals in a round,
/// across all incarnations of all nodes holding their key.
pub(crate) fn signing_violations(nodes: &[&ConsensusNode<'_>]) -> Vec<Violation> {
    let mut by_validator: BTreeMap<usize, Vec<&Authorization>> = BTreeMap::new();
    for node in nodes {
        by_validator
            .entry(node.validator)
            .or_default()
            .extend(node.signed.iter());
    }
    let mut out = Vec::new();
    for (validator, signed) in by_validator {
        let mut votes: BTreeMap<u64, BlockId> = BTreeMap::new();
        let mut proposals: BTreeMap<u64, BlockId> = BTreeMap::new();
        let mut reported = BTreeSet::new();
        for a in signed {
            let (kind, view, block, seen) = match a {
                Authorization::Vote(s) => ("vote", s.view.get(), s.block_id, &mut votes),
                Authorization::Proposal(s) => {
                    ("proposal", s.round.get(), s.block_id, &mut proposals)
                }
                _ => continue,
            };
            if let Some(previous) = seen.insert(view, block)
                && previous != block
                && reported.insert((kind, view))
            {
                out.push(Violation::DoubleSign {
                    validator,
                    kind,
                    view,
                });
            }
        }
    }
    out
}
