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
    BlockId, BlockStore, BlockValidator, CommitId, ConsensusMsg, Digest, ExecutionResult, Executor,
    FetchId, Height, IntentId, MAX_CLOCK_AHEAD, Millis, ParentRef, Payload, ProtocolLimits,
    RequestId, Round, SafetyJournal, SyncKind, SyncRequest, SyncResponse, TimerId, Timing,
    ValidatedBlock, ValidatorId,
};

use crate::cluster::Cluster;
use crate::network::Network;
use crate::node::{Ctx, NodeEvent, NodeIndex, SimNode, TimerHandle};
use crate::queue::BoundedQueue;

use super::byzantine::{Behavior, Env, Program, Roles};
use super::clients::TxKind;

/// Transactions each node's queue holds by default (D-58).
pub const DEFAULT_TX_QUEUE: usize = 4096;

/// The genesis stake-weighted schedule (D-13), as a runtime supplies it.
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

type Validator = BlockValidator<Blake3Hasher, Ed25519Verifier>;

/// One epoch's D-13 schedule, owned (D-165): its set and the set's hash.
#[derive(Clone, Debug)]
pub struct EpochSchedule {
    set: sagittarius_types::ValidatorSet,
    set_hash: Digest,
}

impl EpochSchedule {
    pub fn of(set: &sagittarius_types::ValidatorSet) -> Self {
        Self {
            set: set.clone(),
            set_hash: sagittarius_crypto::validator_set_hash(set),
        }
    }
}

impl LeaderSchedule for EpochSchedule {
    fn leader(&self, view: Round) -> ValidatorId {
        sagittarius_crypto::leader(&self.set, &self.set_hash, view).id()
    }

    fn leader_among(&self, view: Round, eligible: &[bool]) -> Option<ValidatorId> {
        sagittarius_crypto::leader_among(&self.set, &self.set_hash, view, eligible)
            .map(sagittarius_types::Validator::id)
    }
}

/// What a node runs one epoch with (D-165).
#[derive(Clone, Debug)]
struct SimEpoch {
    validator: Validator,
    leaders: EpochSchedule,
}

impl SimEpoch {
    fn of(validator: Validator) -> Self {
        let leaders = EpochSchedule::of(validator.certs().set());
        Self { validator, leaders }
    }

    fn engine(&self) -> Eng {
        Engine::new(&self.validator, self.leaders.clone())
    }

    fn epoch(&self) -> sagittarius_types::EpochNumber {
        self.validator.certs().set().epoch()
    }
}

/// Messages for the next epoch kept until a node starts it.
const NEXT_EPOCH_BUFFER: usize = 1_024;

/// A follower's fetch IDs (D-172), apart from the reducer's.
const FOLLOW_FETCH: u64 = 1 << 62;

/// The executor genesis names (D-123): the toy key-value one (E3.4) unless
/// the scenario runs the exchange (D-126).
pub type Exec = sagittarius_config::AppExecutor<Blake3Hasher, Ed25519Verifier>;
type Eng = Engine<Blake3Hasher, Ed25519Verifier, EpochSchedule>;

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
    genesis: SimEpoch,
    tx_queue: usize,
    pub roles: Roles,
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

    /// The devnet exchange (D-126): the first `clients` simulator clients
    /// funded, client 0 the faucet.
    pub fn exchange(powers: &[u64], timing: Timing, clients: usize) -> Self {
        let accounts = (0..clients).map(|i| {
            sagittarius_types::account_id(&Blake3Hasher, &super::client_signer(i).public_key())
        });
        let genesis = sagittarius_orderbook::ExchangeGenesis::devnet(
            accounts,
            1 << 50,
            Some(super::client_signer(0).public_key()),
        );
        Self {
            net: TestNetwork::with_application(
                powers,
                timing,
                ProtocolLimits::DEFAULT,
                sagittarius_config::Application::Exchange(genesis),
            ),
            tx_queue: DEFAULT_TX_QUEUE,
        }
    }

    /// The same validators, timing and application at protocol `version`
    /// (D-154); version 2 gets epoch length 1,000.
    #[must_use]
    pub fn at_version(self, powers: &[u64], version: u16) -> Self {
        let genesis = self.net.genesis();
        Self {
            net: TestNetwork::with_version(
                powers,
                *genesis.timing(),
                *genesis.limits(),
                genesis.application().clone(),
                Some(version),
            ),
            tx_queue: self.tx_queue,
        }
    }

    /// The same setup with `count` keys outside the genesis set (D-153).
    #[must_use]
    pub fn with_extra(self, count: usize) -> Self {
        Self {
            net: self.net.with_extra(count),
            tx_queue: self.tx_queue,
        }
    }

    /// Whether this setup runs the exchange.
    pub fn is_exchange(&self) -> bool {
        matches!(
            self.net.genesis().application(),
            sagittarius_config::Application::Exchange(_)
        )
    }

    /// One honest node per key: the validators', then the extra ones.
    pub fn parts(&self) -> Parts<'_> {
        self.parts_with(Roles::honest(self.net.members()))
    }

    /// Nodes laid out by `roles`: twins and Byzantine validators (D-49).
    ///
    /// # Panics
    ///
    /// If a node runs a validator outside the set.
    pub fn parts_with(&self, roles: Roles) -> Parts<'_> {
        assert!(
            roles.layout.iter().all(|&v| v < self.net.members()),
            "unknown key in layout"
        );
        Parts {
            net: &self.net,
            genesis: SimEpoch::of(self.net.block_validator()),
            tx_queue: self.tx_queue,
            roles,
        }
    }
}

impl<'a> Parts<'a> {
    /// Epoch 0's engine.
    pub fn engine(&self) -> Eng {
        self.genesis.engine()
    }

    /// One node per entry of the layout (by default one per validator, in
    /// canonical order), all down until started.
    pub fn cluster<Net: Network<ConsensusMsg>>(
        &'a self,
        network: Net,
        seed: u64,
    ) -> Cluster<ConsensusNode<'a>, Net> {
        let nodes = (0..self.roles.layout.len())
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
    /// After GST, an honest node refused an honest leader's proposal because
    /// its justify was below the node's lock (the leader-wait guarantee).
    LockRefusal { node: usize, round: u64 },
    /// An honest node halted (H1): it saw conflicting certified history.
    Halted { node: usize },
    /// A certificate counts an honest validator's vote that it never signed.
    ForgedAttribution {
        node: usize,
        validator: usize,
        view: u64,
    },
    /// E9.5 (D-221): an honest node caught an honest validator: an honest
    /// key would be slashed.
    FalseCatch {
        node: usize,
        validator: usize,
        kind: &'static str,
    },
    /// E9.5 (D-221): an honest node received two conflicting statements
    /// that verify for one slot, from their signer, and did not catch them.
    Uncaught {
        node: usize,
        validator: usize,
        kind: &'static str,
    },
    /// A validator signed two votes in a view or two proposals in a round,
    /// or (E9.5) two state claims for one height and commitment.
    DoubleSign {
        validator: usize,
        kind: &'static str,
        view: u64,
    },
    /// Two nodes reached different state roots at one height.
    RootMismatch { height: usize, a: usize, b: usize },
    /// The executor refused a finalized block (out of order or conflicting).
    ExecutionFailed { node: usize, detail: String },
    /// A node's own state root differs from a certificate (D-127), under
    /// commitment 1, or 2 on protocol version 3 (D-203).
    StateDiverged {
        node: usize,
        height: u64,
        commitment: u8,
    },
    /// D-203, E8.7: a certifying node on protocol version 3 ended the run
    /// with commitment 1 certificates and none under commitment 2.
    NoTreeCertificates { node: NodeIndex },
    /// D-203: the two commitments' certificates at one height name
    /// different blocks.
    CommitmentsSplit { node: NodeIndex, height: u64 },
    /// Two nodes hold different state certificates for one height and
    /// commitment.
    CertificateConflict {
        height: u64,
        commitment: u8,
        a: usize,
        b: usize,
    },
    /// The exchange broke an engine invariant after a block (D-126).
    BrokenBook {
        node: usize,
        height: u64,
        detail: &'static str,
    },
    /// The block store refused a finality batch, or disagrees with the ledger.
    BadFinality { node: usize, detail: String },
    /// An honest sender's lane overflowed after GST (D-58).
    Overflow { node: usize, count: u64, last: u64 },
    /// A cursor went backwards: the applied ledger, the store's finalized
    /// tip, or the tree's committed tip.
    Regressed { node: usize, cursor: &'static str },
    /// After GST, some honest node did not commit a new block within the
    /// derived bound (D-50).
    SlowLiveness {
        bound_ms: u64,
        measured_ms: Option<u64>,
    },
    /// The scenario's progress target was not reached in time.
    NoProgress { wanted: usize, heights: Vec<usize> },
    /// D-104: an honest validator proposed too few of the finalized blocks in
    /// views it leads under D-13 (its views were given to others).
    Sidelined {
        validator: usize,
        led: usize,
        slots: usize,
        min_percent: u32,
    },
    /// D-138: a node signed a vote for a block stamped more than
    /// `MAX_CLOCK_AHEAD` after its own clock.
    ClockAhead {
        node: usize,
        view: u64,
        timestamp: u64,
        clock: u64,
    },
    /// D-151 B1: a finalized block is not of the epoch its height is in (a
    /// suffix block became final, or an epoch started elsewhere).
    WrongEpoch {
        node: usize,
        height: u64,
        epoch: u64,
    },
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
    /// No response to this fetch in time: report `FetchFailed` (D-68).
    FetchTimeout(FetchId),
    /// D-172: a follower asks for the committed range above its tip.
    Poll,
    /// A message a Byzantine behavior delayed; sent without filtering again.
    Release {
        to: NodeIndex,
        msg: Box<ConsensusMsg>,
    },
    /// A client's encoded transaction (an external event, D-53).
    Submit {
        client: usize,
        kind: TxKind,
        tx: Vec<u8>,
    },
}

// Each flag is an independent fact (role, membership, halt, certifying).
#[allow(clippy::struct_excessive_bools)]
pub struct ConsensusNode<'a> {
    parts: &'a Parts<'a>,
    /// This node's position in the cluster.
    pub index: NodeIndex,
    /// Canonical validator index (its key). Twins share one.
    pub validator: usize,
    /// Whether this node's validator is Byzantine (D-49).
    pub byzantine: bool,
    /// The deviation this node applies to its outgoing messages, if any.
    pub program: Option<Program>,
    /// Extra delay on every message an honest node sends (a slow link).
    pub slow_ms: u64,
    /// This node's wall clock minus the virtual clock (D-156): the clock
    /// readings it hands its reducer.
    pub clock_skew_ms: i64,
    state: Option<ConsensusState>,
    /// The epochs this node has run, the current last (D-165); volatile,
    /// rebuilt at start from the store and the executor.
    epochs: Vec<SimEpoch>,
    /// Messages for the next epoch, until this node starts it; volatile.
    next_epoch: Vec<(NodeIndex, ConsensusMsg)>,
    /// Not in the current epoch's set: the node follows by committed
    /// ranges and signs nothing (D-172).
    pub following: bool,
    /// The follower's fetch in flight, and the next fetch number.
    follow_fetch: Option<FetchId>,
    follow_next: u64,
    /// Messages of its own epoch a follower received: none, since only
    /// members are broadcast to (D-170).
    pub heard_following: u64,
    /// The set of each epoch after 0 that has begun, durably (as the node's
    /// store records epochs, D-165).
    epoch_sets: Vec<Vec<sagittarius_types::ValidatorEntry>>,
    journal: MemoryJournal<Vec<u8>>,
    /// Durable finalized chain (D-57).
    pub store: MemoryBlockStore,
    /// Applied blocks, in height order: what execution has seen.
    pub ledger: Vec<ValidatedBlock>,
    /// Durable application state and commit cursor (D-52).
    pub executor: Exec,
    /// State root after each applied height (index 0 is height 1).
    pub roots: Vec<Digest>,
    /// Receipts by kind, over every applied block.
    pub receipts: BTreeMap<&'static str, u64>,
    /// Blocks re-applied from the store at restarts.
    pub replayed: u64,
    /// Pending client transactions; volatile.
    pub queue: BoundedQueue<Vec<u8>>,
    /// Set-change entries to propose, by the epoch they are for (D-149).
    pub set_changes: Vec<(u64, Vec<u8>)>,
    /// Finality batches whose commit proof bridges suffix blocks (D-168).
    pub bridged: u64,
    /// Submissions refused because the queue was full, per client (D-58).
    pub rejected: BTreeMap<usize, u64>,
    /// Every statement this validator signed, across incarnations.
    pub signed: Vec<Authorization>,
    pub halted: bool,
    pub violations: Vec<Violation>,
    timers: BTreeMap<TimerId, TimerHandle>,
    /// Response deadlines of fetches in flight (D-68); volatile.
    fetch_timers: BTreeMap<FetchId, TimerHandle>,
    /// Committed-range fetches sent and served (D-60).
    pub range_fetches: u64,
    pub ranges_served: u64,
    /// D-127: whether this node certifies state roots (exchange scenarios),
    /// its certifier (volatile), the claims certified so far, and its own
    /// votes waiting to be sent.
    certifies: bool,
    certifier: sagittarius_consensus::StateCertifier,
    pub certified: BTreeMap<u64, sagittarius_types::StateClaim>,
    /// D-203: on protocol version 3, the commitment 2 claims certified so
    /// far, and the tree root after each applied height (index 0 is
    /// height 1).
    pub tree_certified: BTreeMap<u64, sagittarius_types::StateClaim>,
    pub tree_roots: Vec<Digest>,
    /// A fault for tests: this node's commitment 2 root is off by one bit,
    /// as a tree that is not deterministic would be (D-203).
    pub tree_fault: bool,
    outgoing_votes: Vec<sagittarius_types::StateVote>,
    /// E9.5 (D-221): what this node caught in what it received.
    pub(crate) detector: super::accountability::Detector,
    /// E9.5: every state claim this validator signed, across incarnations.
    pub signed_claims: Vec<sagittarius_types::StateVote>,
}

impl<'a> ConsensusNode<'a> {
    fn new(parts: &'a Parts<'a>, index: NodeIndex) -> Self {
        let validator = parts.roles.layout[index];
        Self {
            parts,
            index,
            validator,
            byzantine: parts.roles.is_byzantine(validator),
            program: None,
            slow_ms: 0,
            clock_skew_ms: 0,
            state: None,
            epochs: vec![parts.genesis.clone()],
            next_epoch: Vec::new(),
            following: false,
            follow_fetch: None,
            follow_next: 0,
            heard_following: 0,
            epoch_sets: Vec::new(),
            journal: MemoryJournal::new(),
            store: MemoryBlockStore::new(parts.net.genesis().genesis_id()),
            ledger: Vec::new(),
            executor: Exec::new(parts.net.genesis(), Blake3Hasher, Ed25519Verifier),
            roots: Vec::new(),
            receipts: BTreeMap::new(),
            replayed: 0,
            queue: BoundedQueue::new(parts.tx_queue),
            set_changes: Vec::new(),
            bridged: 0,
            rejected: BTreeMap::new(),
            signed: Vec::new(),
            halted: false,
            violations: Vec::new(),
            timers: BTreeMap::new(),
            fetch_timers: BTreeMap::new(),
            range_fetches: 0,
            ranges_served: 0,
            certifies: matches!(
                parts.net.genesis().application(),
                sagittarius_config::Application::Exchange(_)
            ),
            certifier: sagittarius_consensus::StateCertifier::new(),
            certified: BTreeMap::new(),
            tree_certified: BTreeMap::new(),
            tree_roots: Vec::new(),
            tree_fault: false,
            outgoing_votes: Vec::new(),
            detector: super::accountability::Detector::default(),
            signed_claims: Vec::new(),
        }
    }

    pub fn state(&self) -> Option<&ConsensusState> {
        self.state.as_ref()
    }

    pub(crate) fn parts(&self) -> &'a Parts<'a> {
        self.parts
    }

    /// This node's validator's voting power.
    pub fn power(&self) -> u64 {
        self.parts.net.power(self.validator)
    }

    /// Makes this node run `program` on its outgoing messages.
    ///
    /// # Panics
    ///
    /// If the node's validator is not marked Byzantine in the roles: an
    /// honest node never deviates.
    pub fn set_program(&mut self, program: Program) {
        assert!(self.byzantine, "only Byzantine validators deviate");
        self.program = Some(program);
    }

    /// Arms a one-shot fault for this node's next journal append (D-57).
    pub fn inject_journal_fault(&mut self, fault: JournalFault) {
        self.journal.inject(fault);
    }

    /// The voting powers, in set order, of each epoch this node has run.
    pub fn epoch_powers(&self) -> Vec<Vec<u64>> {
        self.epochs
            .iter()
            .map(|e| {
                e.validator
                    .certs()
                    .set()
                    .validators()
                    .iter()
                    .map(|v| v.voting_power().get())
                    .collect()
            })
            .collect()
    }

    /// The members (genesis keys in set order, then the extra ones) of
    /// each epoch's set this node has run, in set order (D-153).
    ///
    /// # Panics
    ///
    /// If a set holds a key the test network does not know.
    pub fn epoch_members(&self) -> Vec<Vec<usize>> {
        self.epochs
            .iter()
            .map(|e| {
                e.validator
                    .certs()
                    .set()
                    .validators()
                    .iter()
                    .map(|v| self.parts.net.member_of(&v.id()).expect("a known key"))
                    .collect()
            })
            .collect()
    }

    /// The members that proposed a block of each epoch in this node's
    /// ledger, ascending.
    ///
    /// # Panics
    ///
    /// If a block names a proposer the test network does not know.
    pub fn epoch_proposers(&self) -> Vec<Vec<usize>> {
        let mut proposers: Vec<std::collections::BTreeSet<usize>> = Vec::new();
        for block in &self.ledger {
            let epoch = usize::try_from(block.header().epoch.get()).expect("small epochs");
            if proposers.len() <= epoch {
                proposers.resize_with(epoch + 1, Default::default);
            }
            proposers[epoch].insert(
                self.parts
                    .net
                    .member_of(&block.header().proposer)
                    .expect("a known key"),
            );
        }
        proposers
            .into_iter()
            .map(|p| p.into_iter().collect())
            .collect()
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
            node: self.index,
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
            .and_then(|()| {
                if record.bridge.is_empty() {
                    self.store.index_qc(record.tip_qc.clone())
                } else {
                    Ok(()) // D-168: the QC certifies a suffix block.
                }
            })
            .and_then(|()| self.store.finalize(commit, &ids, record.proof()));
        match result {
            Ok(()) => {
                if !record.bridge.is_empty() {
                    self.bridged += 1;
                }
                true
            }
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
            self.execute(block);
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
        let engine = self.current_epoch().engine();
        let Some(state) = self.state.as_mut() else {
            return;
        };
        for effect in engine.step(state, input) {
            self.apply(ctx, effect);
        }
    }

    /// Other nodes holding `id`'s key (more than one for twins).
    fn nodes_of(&self, id: &ValidatorId) -> Vec<NodeIndex> {
        self.parts
            .net
            .member_of(id)
            .map(|v| {
                self.parts
                    .roles
                    .nodes_of(v)
                    .filter(|&j| j != self.index)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// D-170: the nodes of the current epoch's other validators, whom
    /// broadcasts reach.
    fn audience(&self) -> Vec<NodeIndex> {
        let roles = &self.parts.roles;
        let set = self.current_epoch().validator.certs().set();
        (0..roles.layout.len())
            .filter(|&j| {
                roles.layout[j] != self.validator
                    && set.index_of(&self.parts.net.id(roles.layout[j])).is_some()
            })
            .collect()
    }

    /// Nodes of every other key.
    fn peers(&self) -> Vec<NodeIndex> {
        let roles = &self.parts.roles;
        (0..roles.layout.len())
            .filter(|&j| roles.layout[j] != self.validator)
            .collect()
    }

    /// Sends through this node's Byzantine program, if it has one.
    fn send_filtered(
        &mut self,
        ctx: &mut Ctx<'_, ConsensusMsg, Local>,
        to: NodeIndex,
        msg: ConsensusMsg,
    ) {
        let Some(program) = self.program.as_mut() else {
            if self.slow_ms == 0 {
                ctx.send(to, msg);
            } else {
                ctx.schedule(
                    self.slow_ms,
                    Local::Release {
                        to,
                        msg: Box::new(msg),
                    },
                );
            }
            return;
        };
        let nodes = ctx.nodes();
        let now = ctx.now();
        let mut env = Env {
            now,
            rng: ctx.rng(),
            net: self.parts.net,
            validator: self.validator,
            nodes,
        };
        for (delay, msg) in program.outgoing(&mut env, to, msg) {
            if delay == 0 {
                ctx.send(to, msg);
            } else {
                ctx.schedule(
                    delay,
                    Local::Release {
                        to,
                        msg: Box::new(msg),
                    },
                );
            }
        }
    }

    fn apply(&mut self, ctx: &mut Ctx<'_, ConsensusMsg, Local>, effect: Effect) {
        match effect {
            Effect::Send { to, msg } => {
                let to = self.nodes_of(&to);
                if !to.is_empty() {
                    ctx.schedule(
                        1,
                        Local::Outbox {
                            to,
                            msg: Box::new(msg),
                        },
                    );
                }
            }
            Effect::Broadcast(msg) => {
                let to = self.audience();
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
            } => self.fetch(ctx, fetch, SyncKind::Ancestors { block_id, max }),
            Effect::FetchCommitted {
                fetch,
                from_height,
                max,
            } => {
                self.range_fetches += 1;
                self.fetch(ctx, fetch, SyncKind::Committed { from_height, max });
            }
            Effect::ServeCommitted { to, request } => {
                let response = self.serve_range(&request);
                let to = self.nodes_of(&to);
                if !to.is_empty() {
                    self.ranges_served += 1;
                    ctx.schedule(
                        1,
                        Local::Outbox {
                            to,
                            msg: Box::new(ConsensusMsg::SyncResponse(response)),
                        },
                    );
                }
            }
            Effect::RequestBatch {
                request,
                max_txs,
                max_bytes,
                ..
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
                self.check_vote_clock(ctx, durable.authorization());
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
            Effect::ApplyCommitted { commit, blocks } => {
                if let Some(result) = self.apply_blocks(blocks) {
                    ctx.schedule(1, Local::Input(Input::ExecutionApplied(commit, result)));
                }
                self.flush_votes(ctx);
            }
            Effect::Halted(_) => self.halted = true,
            Effect::EpochClosed { closing } => self.next_epoch(ctx, closing),
        }
    }

    fn current_epoch(&self) -> &SimEpoch {
        self.epochs.last().unwrap_or(&self.parts.genesis)
    }

    /// The validator of `epoch`, if this node has run it.
    fn epoch_validator(&self, epoch: sagittarius_types::EpochNumber) -> Option<&Validator> {
        self.epochs
            .iter()
            .find(|e| e.epoch() == epoch)
            .map(|e| &e.validator)
    }

    /// The epoch after the one `closing` closed, with the set execution
    /// chose: its validator, rooted at `closing` (D-165, D-166).
    fn following(&self, closing: BlockId) -> Option<SimEpoch> {
        let current = self.current_epoch();
        let next = sagittarius_types::EpochNumber::new(current.epoch().get() + 1);
        let entries = self.executor.system()?.next_validators().to_vec();
        let set = sagittarius_types::ValidatorSet::try_new(
            next,
            entries,
            &sagittarius_crypto::Blake3IdScheme,
        )
        .ok()?;
        Some(SimEpoch::of(current.validator.for_epoch(&set, closing)))
    }

    /// D-165: begin the next epoch on the closing block, at view 0.
    fn next_epoch(&mut self, ctx: &mut Ctx<'_, ConsensusMsg, Local>, closing: ParentRef) {
        let Some(epoch) = self.following(closing.id) else {
            self.bad_finality("no next epoch at a closing block".into());
            return;
        };
        if let Some(system) = self.executor.system() {
            self.epoch_sets.push(system.next_validators().to_vec());
        }
        self.epochs.push(epoch);
        for (_, handle) in std::mem::take(&mut self.timers) {
            ctx.cancel(handle);
        }
        for (_, handle) in std::mem::take(&mut self.fetch_timers) {
            ctx.cancel(handle);
        }
        let root = ParentRef {
            round: Round::ZERO,
            ..closing
        };
        self.state = self.epoch_state(root, &[]);
        self.follow_fetch = None;
        self.following = self.state.is_none();
        if self.following {
            self.next_epoch.clear();
            ctx.schedule(1, Local::Poll);
            return;
        }
        self.step(ctx, Input::Start);
        for (from, msg) in std::mem::take(&mut self.next_epoch) {
            self.handle(ctx, NodeEvent::Message { from, msg });
        }
    }

    /// The reducer state for the current epoch rooted at `committed`, from
    /// the journal; `None` if this node's validator is not in the set.
    fn epoch_state(
        &self,
        committed: ParentRef,
        recent: &[ValidatedBlock],
    ) -> Option<ConsensusState> {
        let net = self.parts.net;
        let validator = &self.current_epoch().validator;
        let records: Vec<_> = self
            .journal
            .recover()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(s, b)| SafetyRecord::from_bytes(&b).ok().map(|r| (s, r)))
            .collect();
        let config = SafetyConfig::new(
            *net.context(),
            validator.certs().set(),
            net.id(self.validator),
        )
        .ok()?;
        let recovered = SafetyRules::recover(config, validator.certs(), &records).ok()?;
        ConsensusState::for_epoch(
            recovered,
            validator.certs().root_certificate(),
            committed,
            *net.genesis().timing(),
            TreeLimits::for_protocol(net.genesis().limits()),
        )
        .ok()
        .map(|state| state.with_recent_chain(recent))
    }

    /// Every epoch up to the one the finalized tip `committed` is in, or
    /// begins (when it closes an epoch, recording that one as the runtime's
    /// store does): sets from the durable records, roots from the ledger
    /// (D-165).
    fn recover_epochs(&mut self, committed: ParentRef) -> Vec<SimEpoch> {
        let mut epochs = vec![self.parts.genesis.clone()];
        let Some(system) = self.executor.system() else {
            return epochs;
        };
        let length = system.epoch_length();
        let boundary = u64::try_from(self.epoch_sets.len() + 1)
            .unwrap_or(u64::MAX)
            .saturating_mul(length);
        if committed.height.get() == boundary {
            self.epoch_sets.push(system.next_validators().to_vec());
        }
        for (i, entries) in self.epoch_sets.iter().enumerate() {
            let number = u64::try_from(i + 1).unwrap_or(u64::MAX);
            let root_height = usize::try_from(number.saturating_mul(length)).unwrap_or(usize::MAX);
            let Some(root) = root_height.checked_sub(1).and_then(|h| self.ledger.get(h)) else {
                break;
            };
            let Ok(set) = sagittarius_types::ValidatorSet::try_new(
                sagittarius_types::EpochNumber::new(number),
                entries.clone(),
                &sagittarius_crypto::Blake3IdScheme,
            ) else {
                break;
            };
            epochs.push(SimEpoch::of(
                self.parts.genesis.validator.for_epoch(&set, root.id()),
            ));
        }
        epochs
    }

    /// A follower answers committed ranges from its store (D-172) and
    /// nothing else.
    fn serve_as_follower(
        &mut self,
        ctx: &mut Ctx<'_, ConsensusMsg, Local>,
        from: NodeIndex,
        msg: &ConsensusMsg,
    ) {
        if let ConsensusMsg::SyncRequest(request) = msg
            && let SyncKind::Committed { .. } = request.kind
        {
            let response = self.serve_range(request);
            if !response.blocks.is_empty() {
                self.ranges_served += 1;
            }
            ctx.schedule(
                1,
                Local::Outbox {
                    to: vec![from],
                    msg: Box::new(ConsensusMsg::SyncResponse(response)),
                },
            );
        }
    }

    /// Routes a message of an epoch (D-151 B3): an earlier epoch's wakes
    /// its sender (D-172), a follower keeps only the next epoch's, and a
    /// later epoch's tells the reducer its epoch closed and waits for the
    /// start. Returns the message if it belongs to the current epoch, or
    /// has none.
    fn route_epoch(
        &mut self,
        ctx: &mut Ctx<'_, ConsensusMsg, Local>,
        from: NodeIndex,
        msg: ConsensusMsg,
    ) -> Option<ConsensusMsg> {
        let net = self.parts.net;
        let Some(epoch) = msg.epoch() else {
            return Some(msg);
        };
        let current = self.current_epoch().epoch();
        let sender = net.id(self.parts.roles.layout[from]);
        if epoch < current {
            self.wake(ctx, from, epoch, &sender);
            return None;
        }
        if self.following {
            // A joiner keeps the next epoch's messages for its
            // start (D-172); a follower ignores the rest, which
            // members do not send it (D-170).
            if epoch == current {
                self.heard_following += 1;
            }
            if epoch.get() == current.get() + 1 && self.next_epoch.len() < NEXT_EPOCH_BUFFER {
                self.next_epoch.push((from, msg));
            }
            return None;
        }
        if epoch > current {
            // A later epoch's message also tells the current
            // reducer that its epoch closed: it syncs up to its
            // boundary.
            let input = Input::Message {
                from: net.id(self.parts.roles.layout[from]),
                msg: msg.clone(),
                now: self.clock(ctx),
            };
            self.step(ctx, input);
            if epoch.get() == current.get() + 1 && self.next_epoch.len() < NEXT_EPOCH_BUFFER {
                self.next_epoch.push((from, msg));
            }
            return None;
        }
        Some(msg)
    }

    /// D-172: a message of an earlier epoch from a member of that epoch: the
    /// sender has not seen the epoch close; a message of this epoch tells
    /// it to sync up to the boundary.
    fn wake(
        &mut self,
        ctx: &mut Ctx<'_, ConsensusMsg, Local>,
        from: NodeIndex,
        epoch: sagittarius_types::EpochNumber,
        sender: &ValidatorId,
    ) {
        let current = self.current_epoch().epoch();
        if self
            .epoch_validator(epoch)
            .is_none_or(|v| v.certs().set().index_of(sender).is_none())
        {
            return;
        }
        let hint = ConsensusMsg::NewView(sagittarius_types::NewView {
            view: Round::new(1),
            high_qc: sagittarius_types::ParentCertificate::EpochStart(current),
        });
        ctx.schedule(
            1,
            Local::Outbox {
                to: vec![from],
                msg: Box::new(hint),
            },
        );
    }

    /// D-172: a follower asks a peer for the committed range above its
    /// finalized tip, one request at a time.
    fn poll(&mut self, ctx: &mut Ctx<'_, ConsensusMsg, Local>) {
        if !self.following || self.follow_fetch.is_some() {
            return;
        }
        let Ok((tip, _)) = self.store.finalized_tip() else {
            return;
        };
        let Some(from_height) = tip.checked_next() else {
            return;
        };
        self.follow_next += 1;
        let fetch = FetchId::new(FOLLOW_FETCH | self.follow_next);
        self.follow_fetch = Some(fetch);
        self.range_fetches += 1;
        let max = self.parts.net.genesis().limits().max_sync_blocks;
        self.fetch(ctx, fetch, SyncKind::Committed { from_height, max });
    }

    /// D-172: a follower's committed range, checked as the node checks it
    /// (`verify_committed`), made final, executed, and the next epoch begun
    /// at its boundary; then the next poll, at once after progress, else
    /// after 4Δ.
    fn on_followed(&mut self, ctx: &mut Ctx<'_, ConsensusMsg, Local>, response: &SyncResponse) {
        let delta = self.parts.net.genesis().timing().delta_ms;
        let Ok((height, id)) = self.store.finalized_tip() else {
            return;
        };
        let tip = ParentRef {
            id,
            height,
            round: Round::ZERO,
            timestamp: Millis::ZERO,
        };
        let validator = self.current_epoch().validator.clone();
        let Ok(committed) = sagittarius_consensus::verify_committed(&validator, &tip, response)
        else {
            ctx.schedule(4 * delta, Local::Poll);
            return;
        };
        let ids: Vec<BlockId> = committed.blocks.iter().map(ValidatedBlock::id).collect();
        self.follow_next += 1;
        let result = committed
            .blocks
            .iter()
            .try_for_each(|b| self.store.insert_validated(b.clone()))
            .and_then(|()| {
                if committed.proof.bridge.is_empty() {
                    self.store.index_qc(committed.proof.tip_qc.clone())
                } else {
                    Ok(())
                }
            })
            .and_then(|()| {
                self.store.finalize(
                    CommitId::new(self.follow_next),
                    &ids,
                    committed.proof.clone(),
                )
            });
        if let Err(e) = result {
            self.bad_finality(format!("follower finalize: {e}"));
            return;
        }
        let last = committed.blocks.last().map(ValidatedBlock::as_parent);
        self.apply_blocks(committed.blocks);
        self.flush_votes(ctx);
        match last {
            Some(last) if validator.boundary() == Some(last.height) => self.next_epoch(ctx, last),
            _ => {
                ctx.schedule(1, Local::Poll);
            }
        }
    }

    /// Sends a sync request to a peer chosen by the fetch ID (so a retry, which
    /// has a new ID, asks someone else) and arms its 4Δ deadline (D-68).
    fn fetch(&mut self, ctx: &mut Ctx<'_, ConsensusMsg, Local>, fetch: FetchId, kind: SyncKind) {
        let peers = self.peers();
        if peers.is_empty() {
            return;
        }
        let offset = usize::try_from(fetch.get() % peers.len() as u64).unwrap_or(0);
        let peer = peers[(self.index + offset) % peers.len()];
        let request = SyncRequest {
            request_id: RequestId::new(fetch.get()),
            kind,
        };
        ctx.schedule(
            1,
            Local::Outbox {
                to: vec![peer],
                msg: Box::new(ConsensusMsg::SyncRequest(request)),
            },
        );
        let deadline = 4 * self.parts.net.genesis().timing().delta_ms;
        let handle = ctx.schedule(deadline, Local::FetchTimeout(fetch));
        if let Some(old) = self.fetch_timers.insert(fetch, handle) {
            ctx.cancel(old);
        }
    }

    /// D-66, D-83: a committed range from the store, by the shared server.
    fn serve_range(&self, request: &SyncRequest) -> SyncResponse {
        sagittarius_consensus::serve_committed(
            &self.store,
            request,
            self.parts.net.genesis().limits(),
        )
    }

    /// D-138, checked from outside the reducer: a vote is signed only for a
    /// block at most `MAX_CLOCK_AHEAD` ahead of this node's clock.
    fn check_vote_clock(&mut self, ctx: &Ctx<'_, ConsensusMsg, Local>, auth: &Authorization) {
        let Authorization::Vote(statement) = auth else {
            return;
        };
        let clock = self.clock(ctx);
        let timestamp = self
            .state
            .as_ref()
            .and_then(|st| st.tree().get(&statement.block_id))
            .and_then(ValidatedBlock::timestamp);
        if let Some(timestamp) = timestamp
            && timestamp.get() > clock.get().saturating_add(MAX_CLOCK_AHEAD.get())
        {
            self.violations.push(Violation::ClockAhead {
                node: self.index,
                view: statement.view.get(),
                timestamp: timestamp.get(),
                clock: clock.get(),
            });
        }
    }

    /// Proposals this node refused for a timestamp too far ahead (D-138).
    pub fn clock_refusals(&self) -> usize {
        self.state
            .as_ref()
            .map_or(0, |st| st.clock_refusals().len())
    }

    /// This node's wall clock: virtual time plus its skew, never below zero.
    fn clock(&self, ctx: &Ctx<'_, ConsensusMsg, Local>) -> Millis {
        Millis::new(ctx.now().saturating_add_signed(self.clock_skew_ms))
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
        let context = self.parts.net.context();
        // D-157: each entry is one byte longer than its transaction from v2.
        let tag = usize::from(context.is_v2());
        let txs = self.queue.reap(
            usize::try_from(max_txs).unwrap_or(usize::MAX),
            usize::try_from(max_bytes).unwrap_or(usize::MAX),
            |tx: &Vec<u8>| tx.len() + tag,
        );
        // A set change for the executed epoch goes first while none is
        // pending; a duplicate is refused as already pending (D-162).
        let system = self
            .executor
            .system()
            .filter(|s| s.pending().is_none())
            .map(|s| s.epoch().get());
        let entries = self
            .set_changes
            .iter()
            .filter(|(epoch, _)| max_txs > 0 && Some(*epoch) == system)
            .map(|(_, entry)| entry.clone())
            .take(1)
            .chain(
                txs.iter()
                    .map(|tx| sagittarius_types::Transaction::to_entry(tx, context)),
            )
            .collect();
        let payload = Payload::new(entries)
            .validate(limits)
            .or_else(|_| Payload::new(Vec::new()).validate(limits));
        if let Ok(payload) = payload {
            let now = self.clock(ctx);
            ctx.schedule(1, Local::Input(Input::BatchReady(request, payload, now)));
        }
    }

    /// Execution: each block must extend the ledger by one. Returns the
    /// last block's result.
    fn apply_blocks(&mut self, blocks: Vec<ValidatedBlock>) -> Option<ExecutionResult> {
        let genesis = self.parts.net.genesis().genesis_id();
        let mut last = None;
        for block in blocks {
            let expected_parent = self.ledger.last().map_or(genesis, ValidatedBlock::id);
            let height = block.height().get();
            if block.header().parent_id != expected_parent || height != self.ledger.len() as u64 + 1
            {
                self.violations.push(Violation::BadApply {
                    node: self.index,
                    height,
                });
                continue;
            }
            last = self.execute(block).or(last);
        }
        last
    }

    /// D-127: after a certified height, sign the root, queue the vote for
    /// every peer, and count it.
    fn certify_own(&mut self, block: &ValidatedBlock, result: &ExecutionResult) {
        if !self.certifies || !sagittarius_types::is_certified_height(block.height()) {
            return;
        }
        let net = self.parts.net;
        // D-203: commitment 1, and from version 3 commitment 2.
        for &commitment in sagittarius_types::commitments(net.context()) {
            let state_root = if commitment == sagittarius_types::COMMITMENT_TREE {
                let Some(&root) = self.tree_roots.last() else {
                    return;
                };
                root
            } else {
                result.state_root
            };
            let claim = sagittarius_types::StateClaim {
                height: block.height(),
                block_id: block.id(),
                commitment,
                state_root,
                // D-152: the set execution chose for the next epoch.
                next_set_hash: self.executor.boundary_set_hash(block.height()),
            };
            // D-151 B3: signed for the block's epoch, by a member of its set.
            let epoch = block.header().epoch;
            if self
                .epoch_validator(epoch)
                .is_none_or(|v| v.certs().set().index_of(&net.id(self.validator)).is_none())
            {
                return;
            }
            let vote = sagittarius_types::StateVote::sign(
                net.signer(self.validator),
                *net.context(),
                epoch,
                claim,
                net.id(self.validator),
            );
            let outcome = self.certifier.own(claim);
            self.on_certified(outcome);
            self.outgoing_votes.push(vote);
            self.signed_claims.push(vote);
            self.on_state_vote(&vote);
        }
    }

    fn on_state_vote(&mut self, vote: &sagittarius_types::StateVote) {
        let Some(validator) = self.epoch_validator(vote.epoch).cloned() else {
            return;
        };
        let certs = validator.certs();
        let Ok(verified) = certs.verify_state_vote(vote) else {
            return;
        };
        let applied = Height::new(self.ledger.len() as u64);
        let outcome = self.certifier.add(certs, verified, applied);
        self.on_certified(outcome);
    }

    fn on_certified(&mut self, outcome: sagittarius_consensus::Certified) {
        match outcome {
            sagittarius_consensus::Certified::Nothing => {}
            sagittarius_consensus::Certified::Formed(cert) => {
                let claim = *cert.claim();
                if claim.commitment == sagittarius_types::COMMITMENT_TREE {
                    self.tree_certified.insert(claim.height.get(), claim);
                } else {
                    self.certified.insert(claim.height.get(), claim);
                }
            }
            sagittarius_consensus::Certified::Diverged { ours, .. } => {
                self.violations.push(Violation::StateDiverged {
                    node: self.index,
                    height: ours.height.get(),
                    commitment: ours.commitment,
                });
            }
        }
    }

    /// Sends the state votes this node queued.
    fn flush_votes(&mut self, ctx: &mut Ctx<'_, ConsensusMsg, Local>) {
        for vote in std::mem::take(&mut self.outgoing_votes) {
            let to = self.audience();
            ctx.schedule(
                1,
                Local::Outbox {
                    to,
                    msg: Box::new(ConsensusMsg::StateVote(vote)),
                },
            );
        }
    }

    /// Runs one block through the executor and appends it to the ledger.
    fn execute(&mut self, block: ValidatedBlock) -> Option<ExecutionResult> {
        match self.executor.apply_committed(&block) {
            Ok(result) => {
                for receipt in &result.receipts {
                    let kind = self.executor.receipt_kind(receipt);
                    *self.receipts.entry(kind).or_default() += 1;
                }
                // D-126: the book keeps every engine invariant at every node.
                if let Some(Err(detail)) = self
                    .executor
                    .exchange()
                    .map(sagittarius_orderbook::Exchange::audit)
                {
                    self.violations.push(Violation::BrokenBook {
                        node: self.index,
                        height: block.height().get(),
                        detail,
                    });
                }
                self.roots.push(result.state_root);
                if let Some(exchange) = self.executor.exchange() {
                    let mut root = exchange.tree().root();
                    if self.tree_fault {
                        let mut bytes = *root.as_bytes();
                        bytes[0] ^= 1;
                        root = Digest::new(bytes);
                    }
                    self.tree_roots.push(root);
                }
                self.certify_own(&block, &result);
                self.ledger.push(block);
                Some(result)
            }
            Err(e) => {
                self.violations.push(Violation::ExecutionFailed {
                    node: self.index,
                    detail: e.to_string(),
                });
                None
            }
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
                if let Some(program) = self.program.as_mut() {
                    program.incoming(&msg);
                }
                // E9.5 (D-221): the detector sees everything that arrives.
                let sender = net.id(self.parts.roles.layout[from]);
                self.detector.observe(net, sender, &msg);
                // D-151 B3: consensus messages count only in their own
                // epoch; the next epoch's wait until this node starts it.
                let Some(msg) = self.route_epoch(ctx, from, msg) else {
                    return;
                };
                if let ConsensusMsg::StateVote(vote) = &msg {
                    if self.state.is_some() {
                        self.on_state_vote(vote);
                    }
                    return;
                }
                if let ConsensusMsg::SyncResponse(response) = &msg
                    && let Some(handle) = self
                        .fetch_timers
                        .remove(&FetchId::new(response.request_id.get()))
                {
                    ctx.cancel(handle);
                    if self.follow_fetch == Some(FetchId::new(response.request_id.get())) {
                        self.follow_fetch = None;
                        self.on_followed(ctx, response);
                        return;
                    }
                }
                if self.following {
                    self.serve_as_follower(ctx, from, &msg);
                    return;
                }
                let input = Input::Message {
                    from: net.id(self.parts.roles.layout[from]),
                    msg,
                    now: self.clock(ctx),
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
                    self.send_filtered(ctx, j, (*msg).clone());
                }
            }
            NodeEvent::Local(Local::Release { to, msg }) => ctx.send(to, *msg),
            NodeEvent::Local(Local::FetchTimeout(fetch)) => {
                if self.fetch_timers.remove(&fetch).is_some() {
                    if self.follow_fetch == Some(fetch) {
                        self.follow_fetch = None;
                        ctx.schedule(1, Local::Poll);
                    } else {
                        self.step(ctx, Input::FetchFailed(fetch));
                    }
                }
            }
            NodeEvent::Local(Local::Poll) => self.poll(ctx),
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
        self.follow_fetch = None;
        self.certifier = sagittarius_consensus::StateCertifier::new();
        self.outgoing_votes.clear();
        self.detector.crash();
        self.journal = self.journal.restart();
        self.timers.clear();
        self.fetch_timers.clear();
        self.queue.clear();
    }

    fn start(&mut self, ctx: &mut Ctx<'_, ConsensusMsg, Local>) {
        let Some(mut committed) = self.recover_from_store() else {
            return;
        };
        self.epochs = self.recover_epochs(committed);
        if self.current_epoch().validator.certs().root() == committed.id {
            committed.round = Round::ZERO; // D-166: the root ranks as view 0.
        }
        // D-103: the root's activity, from the last finalized blocks of
        // this epoch (D-151 B3).
        let tip = usize::try_from(committed.height.get()).unwrap_or(usize::MAX);
        let window = usize::try_from(sagittarius_consensus::WINDOW).unwrap_or(usize::MAX);
        let epoch = self.current_epoch().epoch();
        let recent: Vec<ValidatedBlock> = self.ledger
            [tip.saturating_sub(window)..tip.min(self.ledger.len())]
            .iter()
            .filter(|b| b.header().epoch == epoch)
            .cloned()
            .collect();
        self.state = self.epoch_state(committed, &recent);
        self.following = self.state.is_none();
        self.follow_fetch = None;
        if self.following {
            ctx.schedule(1, Local::Poll);
        }
        self.timers.clear();
        self.flush_votes(ctx);
        self.step(ctx, Input::Start);
    }
}

/// Pairs of nodes whose state roots differ at a common height.
pub(crate) fn root_violations(nodes: &[&ConsensusNode<'_>]) -> Vec<Violation> {
    let mut out = Vec::new();
    for (i, x) in nodes.iter().enumerate() {
        for y in nodes.iter().skip(i + 1) {
            if let Some(h) = x.roots.iter().zip(&y.roots).position(|(r, s)| r != s) {
                out.push(Violation::RootMismatch {
                    height: h + 1,
                    a: x.index,
                    b: y.index,
                });
            }
        }
    }
    out
}

/// D-151 B1, B2: on a version 2 chain the block at height h is of epoch
/// (h - 1) / L, so no suffix block is ever final.
pub(crate) fn epoch_violations(nodes: &[&ConsensusNode<'_>]) -> Vec<Violation> {
    let mut out = Vec::new();
    for node in nodes {
        let Some(length) = node
            .parts
            .net
            .genesis()
            .epoch_length()
            .filter(|_| node.parts.net.context().is_v2())
        else {
            continue;
        };
        if let Some(block) = node
            .ledger
            .iter()
            .find(|b| b.header().epoch.get() != (b.height().get() - 1) / length)
        {
            out.push(Violation::WrongEpoch {
                node: node.index,
                height: block.height().get(),
                epoch: block.header().epoch.get(),
            });
        }
    }
    out
}

/// A node's certified claims under `commitment`.
fn claims<'n>(
    node: &'n ConsensusNode<'_>,
    commitment: u8,
) -> &'n BTreeMap<u64, sagittarius_types::StateClaim> {
    if commitment == sagittarius_types::COMMITMENT_TREE {
        &node.tree_certified
    } else {
        &node.certified
    }
}

/// Pairs of nodes holding different certified claims at one height (D-127),
/// under either commitment (D-203).
pub(crate) fn certificate_violations(nodes: &[&ConsensusNode<'_>]) -> Vec<Violation> {
    let mut out = Vec::new();
    for commitment in [
        sagittarius_types::COMMITMENT_LTHASH,
        sagittarius_types::COMMITMENT_TREE,
    ] {
        for (i, x) in nodes.iter().enumerate() {
            for y in nodes.iter().skip(i + 1) {
                if let Some((&height, _)) = claims(x, commitment)
                    .iter()
                    .find(|(h, c)| claims(y, commitment).get(h).is_some_and(|d| d != *c))
                {
                    out.push(Violation::CertificateConflict {
                        height,
                        commitment,
                        a: x.index,
                        b: y.index,
                    });
                }
            }
        }
    }
    out
}

/// D-203, E8.7: on protocol version 3, a node that certified commitment 1
/// certified commitment 2 too, and at a height certified under both, both
/// name the same block. A run where commitment 2 never certified would
/// otherwise pass the other checks unnoticed.
pub(crate) fn tree_certificate_violations(nodes: &[&ConsensusNode<'_>]) -> Vec<Violation> {
    let mut out = Vec::new();
    for node in nodes {
        let net = node.parts.net;
        if !node.certifies
            || !sagittarius_types::commitments(net.context())
                .contains(&sagittarius_types::COMMITMENT_TREE)
        {
            continue;
        }
        // A node whose own tree root diverged stores no commitment 2
        // certificate, and already says why.
        let diverged = node.violations.iter().any(|v| {
            matches!(v, Violation::StateDiverged { commitment, .. }
                if *commitment == sagittarius_types::COMMITMENT_TREE)
        });
        if !diverged && !node.certified.is_empty() && node.tree_certified.is_empty() {
            out.push(Violation::NoTreeCertificates { node: node.index });
        }
        if let Some((&height, _)) = node.tree_certified.iter().find(|(h, c)| {
            node.certified
                .get(h)
                .is_some_and(|d| d.block_id != c.block_id)
        }) {
            out.push(Violation::CommitmentsSplit {
                node: node.index,
                height,
            });
        }
    }
    out
}

/// Pairs of nodes whose ledgers disagree at some height.
pub(crate) fn prefix_violations(nodes: &[&ConsensusNode<'_>]) -> Vec<Violation> {
    let mut out = Vec::new();
    for (i, x) in nodes.iter().enumerate() {
        for y in nodes.iter().skip(i + 1) {
            let n = x.ledger.len().min(y.ledger.len());
            if let Some(h) = (0..n).find(|&h| x.ledger[h].id() != y.ledger[h].id()) {
                out.push(Violation::Fork {
                    height: h + 1,
                    a: x.index,
                    b: y.index,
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
    let mut claims_of: BTreeMap<usize, Vec<&sagittarius_types::StateVote>> = BTreeMap::new();
    for node in nodes {
        by_validator
            .entry(node.validator)
            .or_default()
            .extend(node.signed.iter());
        claims_of
            .entry(node.validator)
            .or_default()
            .extend(node.signed_claims.iter());
    }
    let mut out = Vec::new();
    for (validator, signed) in by_validator {
        // Views restart in each epoch (D-151 B3): a slot is (epoch, view).
        let mut votes: BTreeMap<(u64, u64), BlockId> = BTreeMap::new();
        let mut proposals: BTreeMap<(u64, u64), BlockId> = BTreeMap::new();
        let mut reported = BTreeSet::new();
        // E9.5 (D-221): state claims too, by (epoch, height, commitment).
        let mut claims: BTreeMap<(u64, u64, u8), sagittarius_types::StateClaim> = BTreeMap::new();
        for vote in claims_of.get(&validator).into_iter().flatten() {
            let slot = (
                vote.epoch.get(),
                vote.claim.height.get(),
                vote.claim.commitment,
            );
            if let Some(previous) = claims.insert(slot, vote.claim)
                && previous != vote.claim
                && reported.insert(("state", (slot.0, slot.1)))
            {
                out.push(Violation::DoubleSign {
                    validator,
                    kind: "state",
                    view: slot.1,
                });
            }
        }
        for a in signed {
            let (kind, slot, block, seen) = match a {
                Authorization::Vote(s) => (
                    "vote",
                    (s.epoch.get(), s.view.get()),
                    s.block_id,
                    &mut votes,
                ),
                Authorization::Proposal(s) => (
                    "proposal",
                    (s.epoch.get(), s.round.get()),
                    s.block_id,
                    &mut proposals,
                ),
                _ => continue,
            };
            let view = slot.1;
            if let Some(previous) = seen.insert(slot, block)
                && previous != block
                && reported.insert((kind, slot))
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

/// Honest votes signed so far: `(view, block)` per honest validator. Every
/// honest validator has an entry, so a missing key means Byzantine.
pub(crate) type HonestVotes = BTreeMap<usize, BTreeSet<(u64, BlockId)>>;

/// Honest signers of `block`'s justify QC whose vote is not genuine: either
/// that validator never signed the statement, or the certificate's signature
/// is not its Ed25519 signature over it. Checked independently of the
/// reducer's verifier (D-63). Signers are members (genesis keys by index,
/// then the extra ones), read from the set of the QC's epoch as `node`
/// knows it; a QC of an epoch `node` has not run is skipped.
pub(crate) fn forged_signers(
    node: &ConsensusNode<'_>,
    block: &ValidatedBlock,
    votes: &HonestVotes,
) -> Vec<(usize, u64)> {
    use sagittarius_types::{
        CertificateProof, Domain, Encode, VerifiedParent, Verifier, VoteStatement,
    };
    let net = node.parts.net;
    let VerifiedParent::Quorum(qc) = block.justify() else {
        return Vec::new();
    };
    let cert = qc.qc();
    let statement = VoteStatement {
        context: *net.context(),
        epoch: cert.epoch,
        view: cert.view,
        block_id: cert.block_id,
    }
    .to_canonical_bytes();
    let Some(epoch) = node.epochs.iter().find(|e| e.epoch() == cert.epoch) else {
        return Vec::new();
    };
    let set = epoch.validator.certs().set();
    let CertificateProof::Individual(signatures) = &cert.proof;
    let mut out = Vec::new();
    for (signer, signature) in cert.signers.iter().zip(signatures) {
        let entry = &set.validators()[signer];
        let member = net.member_of(&entry.id()).expect("a known key");
        let Some(signed) = votes.get(&member) else {
            continue; // Byzantine: may sign anything.
        };
        let key = entry.public_key();
        let genuine = signed.contains(&(cert.view.get(), cert.block_id))
            && Ed25519Verifier
                .verify(key, Domain::VoteSignature, &statement, signature)
                .is_ok();
        if !genuine {
            out.push((member, cert.view.get()));
        }
    }
    out
}

/// Certificates in honest ledgers that count an honest validator's vote it
/// never cast (see [`forged_signers`]).
pub(crate) fn attribution_violations(nodes: &[&ConsensusNode<'_>]) -> Vec<Violation> {
    let mut votes: HonestVotes = BTreeMap::new();
    for node in nodes {
        let signed = votes.entry(node.validator).or_default();
        for a in &node.signed {
            if let Authorization::Vote(s) = a {
                signed.insert((s.view.get(), s.block_id));
            }
        }
    }
    let mut out = Vec::new();
    let mut reported = BTreeSet::new();
    for node in nodes {
        for block in &node.ledger {
            for (validator, view) in forged_signers(node, block, &votes) {
                if reported.insert((validator, view)) {
                    out.push(Violation::ForgedAttribution {
                        node: node.index,
                        validator,
                        view,
                    });
                }
            }
        }
    }
    out
}
