//! The node runtime (D-82): one reducer on a Tokio task, with its effects
//! executed over the transport, the safety journal, the block store, the toy
//! executor, and timers.
//!
//! Start-up follows D-85: lock the data directory, recover the safety rules
//! from the journal (every certificate verified again), open the block store
//! (its tip checked against the tip's commit proof), rebuild the executor by
//! replaying finalized blocks through anchored ranges, root the reducer at
//! the store's tip, start the transport, and feed `Start`.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use sagittarius_config::ValidatedGenesis;
use sagittarius_consensus::{
    ConsensusState, Effect, Engine, FinalityRecord, Input, TreeLimits, serve_committed,
};
use sagittarius_crypto::{Blake3Hasher, Ed25519Signer, Ed25519Verifier};
use sagittarius_execution::{BodyLimits, KvExecutor};
use sagittarius_network::{
    Config as NetConfig, FrameLimits, Identity, Inbound, Local, NoiseKeys, Transport,
};
use sagittarius_pacemaker::LeaderSchedule;
use sagittarius_safety::{SafetyConfig, SafetyRecord, SafetyRules};
use sagittarius_storage::journal::COMPACT_AT;
use sagittarius_storage::{BlockDb, DataDir, DbError, DirError, Journal, JournalError};
use sagittarius_types::{
    BlockId, BlockStore, CommitId, ConsensusMsg, Digest, ExecutionResult, Executor, FetchId,
    Height, InlinePayload, ParentRef, Payload, RequestId, Round, SafetyJournal, SyncKind,
    SyncRequest, TimerId, ValidatedBlock, ValidatorId,
};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep_until};

use crate::fetch::Fetches;

/// Blocks replayed per anchored read at start-up.
const REPLAY_CHUNK: u64 = 64;

/// What a node needs to run. None of it is consensus data except the genesis.
#[derive(Clone)]
pub struct NodeSpec {
    pub genesis: Arc<ValidatedGenesis>,
    /// The consensus key (E4.5 moves key handling out of process memory).
    pub signer: Arc<Ed25519Signer>,
    pub noise: NoiseKeys,
    pub data_dir: PathBuf,
    pub listen: SocketAddr,
    /// Where to dial each validator with a higher ID (D-77).
    pub peers: BTreeMap<ValidatorId, SocketAddr>,
    /// Journal compaction threshold (D-79).
    pub compact_at: u64,
    /// Redial backoff bounds (D-77).
    pub backoff: (Duration, Duration),
}

impl fmt::Debug for NodeSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NodeSpec")
            .field("data_dir", &self.data_dir)
            .field("listen", &self.listen)
            .field("peers", &self.peers)
            .finish_non_exhaustive()
    }
}

impl NodeSpec {
    pub fn new(
        genesis: Arc<ValidatedGenesis>,
        signer: Arc<Ed25519Signer>,
        noise: NoiseKeys,
        data_dir: PathBuf,
        listen: SocketAddr,
    ) -> Self {
        Self {
            genesis,
            signer,
            noise,
            data_dir,
            listen,
            peers: BTreeMap::new(),
            compact_at: COMPACT_AT,
            backoff: (Duration::from_millis(50), Duration::from_secs(5)),
        }
    }
}

#[derive(Debug)]
pub enum NodeError {
    /// The signing key is not a member of the genesis validator set.
    NotAValidator,
    Dir(DirError),
    Journal(JournalError),
    /// The safety journal or the block store did not recover consistently.
    Recovery(String),
    Store(DbError),
    Execution(String),
    Transport(std::io::Error),
}

impl fmt::Display for NodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAValidator => write!(f, "the signing key is not a genesis validator"),
            Self::Dir(e) => write!(f, "{e}"),
            Self::Journal(e) => write!(f, "{e}"),
            Self::Recovery(e) => write!(f, "recovery: {e}"),
            Self::Store(e) => write!(f, "{e}"),
            Self::Execution(e) => write!(f, "execution: {e}"),
            Self::Transport(e) => write!(f, "transport: {e}"),
        }
    }
}

impl std::error::Error for NodeError {}

impl From<DirError> for NodeError {
    fn from(e: DirError) -> Self {
        Self::Dir(e)
    }
}

impl From<JournalError> for NodeError {
    fn from(e: JournalError) -> Self {
        Self::Journal(e)
    }
}

impl From<DbError> for NodeError {
    fn from(e: DbError) -> Self {
        Self::Store(e)
    }
}

/// What a running node reports after each batch of work.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub started: bool,
    /// Finalized tip acknowledged by storage.
    pub committed: Height,
    pub committed_id: Option<BlockId>,
    pub view: Round,
    pub last_voted: Round,
    pub locked_view: Round,
    pub applied: Height,
    pub state_root: Option<Digest>,
    pub halted: bool,
    pub journal_failed: bool,
    /// Finalized blocks replayed into the executor at start-up (D-85).
    pub replayed: u64,
    pub range_fetches: u64,
    pub ranges_served: u64,
    pub fetches_failed: u64,
    /// Sync answers refused: not from the peer asked, or too late (D-84).
    pub sync_dropped: u64,
}

/// A running node.
pub struct NodeHandle {
    pub id: ValidatorId,
    pub local_addr: SocketAddr,
    status: watch::Receiver<Status>,
    stop: watch::Sender<bool>,
    task: JoinHandle<Result<(), NodeError>>,
}

impl fmt::Debug for NodeHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NodeHandle")
            .field("id", &self.id)
            .field("local_addr", &self.local_addr)
            .finish_non_exhaustive()
    }
}

impl NodeHandle {
    pub fn status(&self) -> Status {
        self.status.borrow().clone()
    }

    /// Waits until `done` holds for the status, or `timeout` passes.
    ///
    /// # Errors
    ///
    /// The last status, if it never held (or the node stopped).
    pub async fn wait_for(
        &mut self,
        timeout: Duration,
        done: impl Fn(&Status) -> bool,
    ) -> Result<Status, Status> {
        let found = {
            let wait = self.status.wait_for(|s| done(s));
            match tokio::time::timeout(timeout, wait).await {
                Ok(Ok(s)) => Some(s.clone()),
                _ => None,
            }
        };
        found.ok_or_else(|| self.status())
    }

    /// Stops the node cleanly.
    ///
    /// # Errors
    ///
    /// The error that stopped the node earlier, if any.
    pub async fn stop(self) -> Result<(), NodeError> {
        let _ = self.stop.send(true);
        self.task.await.unwrap_or(Ok(()))
    }

    /// Aborts the node's task: in-memory state is lost as in a crash, and
    /// only what storage already acknowledged survives.
    pub async fn kill(self) {
        self.task.abort();
        let _ = self.task.await;
    }
}

/// Recovers and starts a node (D-85).
///
/// # Errors
///
/// If the key is not a validator, the data directory is locked or belongs to
/// another chain, the journal or store does not recover, or the listen
/// address cannot be bound.
pub async fn start(spec: NodeSpec) -> Result<NodeHandle, NodeError> {
    let (ready_tx, ready_rx) = oneshot::channel();
    let (status_tx, status_rx) = watch::channel(Status::default());
    let (stop_tx, stop_rx) = watch::channel(false);
    let task = tokio::spawn(run(spec, ready_tx, stop_rx, status_tx));
    match ready_rx.await {
        Ok((id, local_addr)) => Ok(NodeHandle {
            id,
            local_addr,
            status: status_rx,
            stop: stop_tx,
            task,
        }),
        Err(_) => Err(match task.await {
            Ok(Err(e)) => e,
            _ => NodeError::Recovery("node task ended during start-up".into()),
        }),
    }
}

/// The genesis leader schedule (D-13).
struct GenesisLeaders<'a>(&'a ValidatedGenesis);

impl LeaderSchedule for GenesisLeaders<'_> {
    fn leader(&self, view: Round) -> ValidatorId {
        self.0.leader(view).id()
    }
}

type Validator<'a> = sagittarius_types::BlockValidator<'a, Blake3Hasher, Ed25519Verifier>;
type Eng<'a> = Engine<'a, Blake3Hasher, Ed25519Verifier, GenesisLeaders<'a>>;
type Exec = KvExecutor<Blake3Hasher, Ed25519Verifier>;

/// What start-up recovered (D-85).
struct Boot<'a> {
    dir: DataDir,
    journal: Journal<SafetyRecord>,
    store: BlockDb<'a, Blake3Hasher, Ed25519Verifier>,
    executor: Exec,
    state: ConsensusState,
    last_result: Option<ExecutionResult>,
    replayed: u64,
}

fn boot<'a>(
    spec: &NodeSpec,
    genesis: &'a ValidatedGenesis,
    verifier: &'a Ed25519Verifier,
    me: ValidatorId,
) -> Result<Boot<'a>, NodeError> {
    let dir = DataDir::open(&spec.data_dir, genesis.context())?;
    let journal = dir.journal(SafetyRecord::from_bytes, spec.compact_at)?;
    let config = SafetyConfig::new(*genesis.context(), genesis.validator_set(), me)
        .map_err(|_| NodeError::NotAValidator)?;
    let recovered = SafetyRules::recover(
        config,
        &genesis.cert_verifier(verifier),
        &journal.recover()?,
    )
    .map_err(|e| NodeError::Recovery(format!("safety journal: {e}")))?;
    let store = BlockDb::open(&dir.blocks_path(), genesis.block_validator(verifier))?;
    let (tip, tip_id) = store.finalized_tip()?;
    let mut executor = KvExecutor::new(
        Blake3Hasher,
        Ed25519Verifier,
        *genesis.context(),
        *genesis.limits(),
        BodyLimits::DEFAULT,
    );
    let mut committed = ParentRef::genesis(genesis.genesis_id());
    let mut last_result = None;
    let mut replayed = 0;
    let mut from = 1;
    while from <= tip.get() {
        let to = (from + REPLAY_CHUNK - 1).min(tip.get());
        let blocks = store
            .finalized_range(Height::new(from), Height::new(to))?
            .ok_or_else(|| NodeError::Recovery(format!("finalized blocks {from}..={to}")))?;
        for block in blocks {
            if block.header().parent_id != committed.id {
                return Err(NodeError::Recovery(format!(
                    "finalized block {} does not extend {}",
                    block.id(),
                    committed.id
                )));
            }
            let result = executor
                .apply_committed(&block)
                .map_err(|e| NodeError::Execution(e.to_string()))?;
            committed = block.as_parent();
            last_result = Some(result);
            replayed += 1;
        }
        from = to + 1;
    }
    if committed.id != tip_id {
        return Err(NodeError::Recovery(
            "replay did not reach the store's tip".into(),
        ));
    }
    let state = ConsensusState::new(
        recovered,
        genesis.genesis_id(),
        committed,
        *genesis.timing(),
        TreeLimits::for_protocol(genesis.limits()),
    )
    .map_err(|e| NodeError::Recovery(e.to_string()))?;
    Ok(Boot {
        dir,
        journal,
        store,
        executor,
        state,
        last_result,
        replayed,
    })
}

async fn run(
    spec: NodeSpec,
    ready: oneshot::Sender<(ValidatorId, SocketAddr)>,
    mut stop: watch::Receiver<bool>,
    status: watch::Sender<Status>,
) -> Result<(), NodeError> {
    let genesis: &ValidatedGenesis = &spec.genesis;
    let verifier = Ed25519Verifier;
    let me = genesis
        .validator_set()
        .validators()
        .iter()
        .find(|v| *v.public_key() == spec.signer.public_key())
        .map(sagittarius_types::Validator::id)
        .ok_or(NodeError::NotAValidator)?;
    let validator: Validator<'_> = genesis.block_validator(&verifier);
    let leaders = GenesisLeaders(genesis);
    let engine = Engine::new(&validator, &leaders);
    let boot = boot(&spec, genesis, &verifier, me)?;

    let local = Local {
        context: *genesis.context(),
        set: genesis.validator_set().clone(),
        keys: spec.noise.clone(),
        identity: Identity::sign(&*spec.signer, genesis.context(), &spec.noise.public),
        limits: FrameLimits::new(*genesis.limits()),
    };
    let mut net = NetConfig::new(me, spec.listen);
    net.peers.clone_from(&spec.peers);
    (net.backoff_min, net.backoff_max) = spec.backoff;
    let (transport, mut inbox) = Transport::start(local, net)
        .await
        .map_err(NodeError::Transport)?;
    let local_addr = transport.local_addr();
    let empty = Payload::new(Vec::new())
        .validate(genesis.limits())
        .map_err(|e| NodeError::Recovery(format!("empty payload: {e}")))?;
    let mut peers: Vec<ValidatorId> = genesis
        .validator_set()
        .validators()
        .iter()
        .map(sagittarius_types::Validator::id)
        .filter(|id| *id != me)
        .collect();
    peers.sort();

    let mut rt = Runtime {
        engine: &engine,
        genesis,
        signer: &spec.signer,
        state: boot.state,
        journal: boot.journal,
        store: boot.store,
        executor: boot.executor,
        transport,
        peers,
        fetches: Fetches::default(),
        timers: BTreeMap::new(),
        pending: VecDeque::from([Input::Start]),
        empty,
        status: Status {
            replayed: boot.replayed,
            state_root: boot.last_result.map(|r| r.state_root),
            ..Status::default()
        },
        _dir: boot.dir,
    };
    if ready.send((me, local_addr)).is_err() {
        return Ok(());
    }
    let result = rt.serve(&mut inbox, &mut stop, &status).await;
    rt.transport.shutdown().await;
    result
}

struct Runtime<'a> {
    engine: &'a Eng<'a>,
    genesis: &'a ValidatedGenesis,
    signer: &'a Ed25519Signer,
    state: ConsensusState,
    journal: Journal<SafetyRecord>,
    store: BlockDb<'a, Blake3Hasher, Ed25519Verifier>,
    executor: Exec,
    transport: Transport,
    /// Every other validator, sorted.
    peers: Vec<ValidatorId>,
    fetches: Fetches,
    timers: BTreeMap<TimerId, Instant>,
    pending: VecDeque<Input>,
    /// The payload proposed until the mempool exists (E4.4).
    empty: InlinePayload,
    status: Status,
    /// Held for the node's lifetime: the lock on the data directory.
    _dir: DataDir,
}

impl Runtime<'_> {
    async fn serve(
        &mut self,
        inbox: &mut mpsc::Receiver<Inbound>,
        stop: &mut watch::Receiver<bool>,
        status: &watch::Sender<Status>,
    ) -> Result<(), NodeError> {
        loop {
            self.drain()?;
            self.publish(status);
            let wake = self.next_wake();
            tokio::select! {
                _ = stop.changed() => return Ok(()),
                inbound = inbox.recv() => match inbound {
                    Some(inbound) => self.receive(inbound),
                    None => return Ok(()),
                },
                () = sleep_until(wake.unwrap_or_else(Instant::now)), if wake.is_some() => {
                    self.fire(Instant::now());
                }
            }
        }
    }

    fn drain(&mut self) -> Result<(), NodeError> {
        while let Some(input) = self.pending.pop_front() {
            if matches!(input, Input::Start) {
                self.status.started = true;
            }
            for effect in self.engine.step(&mut self.state, input) {
                self.apply(effect)?;
            }
        }
        Ok(())
    }

    fn publish(&mut self, status: &watch::Sender<Status>) {
        let committed = self.state.committed();
        let safety = self.state.safety().durable();
        let s = &mut self.status;
        s.committed = committed.height;
        s.committed_id = Some(committed.id);
        s.view = self.state.current_view();
        s.last_voted = safety.last_voted_view();
        s.locked_view = safety.locked_qc().view();
        s.applied = self.executor.applied_height();
        s.fetches_failed = self.fetches.failed;
        s.sync_dropped = self.fetches.dropped;
        status.send_replace(s.clone());
    }

    fn next_wake(&self) -> Option<Instant> {
        let timer = self.timers.values().min().copied();
        match (timer, self.fetches.next_deadline()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// Timers and fetch deadlines due at `now`, in deadline then ID order.
    fn fire(&mut self, now: Instant) {
        let mut due: Vec<(Instant, TimerId)> = self
            .timers
            .iter()
            .filter(|(_, at)| **at <= now)
            .map(|(t, at)| (*at, *t))
            .collect();
        due.sort();
        for (_, timer) in due {
            self.timers.remove(&timer);
            self.pending.push_back(Input::TimerExpired(timer));
        }
        for fetch in self.fetches.expire(now) {
            self.pending.push_back(Input::FetchFailed(fetch));
        }
    }

    /// D-84: a sync answer reaches the reducer only from the peer asked.
    fn receive(&mut self, inbound: Inbound) {
        let from = inbound.from;
        let msg = inbound.msg;
        if let ConsensusMsg::SyncResponse(r) = &msg
            && !self.fetches.answer(FetchId::new(r.request_id.get()), from)
        {
            return;
        }
        self.pending.push_back(Input::Message { from, msg });
    }

    fn delta(&self) -> Duration {
        Duration::from_millis(self.genesis.timing().delta_ms)
    }

    /// Sends a sync request to a connected peer chosen by the fetch ID and
    /// arms its 4Δ deadline (D-68, D-84). With no peer connected, the fetch
    /// simply fails at its deadline, so retries are paced.
    fn fetch(&mut self, fetch: FetchId, kind: SyncKind) {
        let connected: Vec<ValidatorId> = self
            .peers
            .iter()
            .filter(|p| self.transport.stats(p).is_some_and(|s| s.connected))
            .copied()
            .collect();
        let peer = Fetches::choose(fetch, &connected);
        if let Some(peer) = peer {
            let request = SyncRequest {
                request_id: RequestId::new(fetch.get()),
                kind,
            };
            let _ = self
                .transport
                .send(&peer, &ConsensusMsg::SyncRequest(request));
        }
        self.fetches
            .start(fetch, peer, Instant::now() + 4 * self.delta());
    }

    /// One finality batch: blocks, the tip's QC, then the atomic finalize.
    fn write_finality(&mut self, commit: CommitId, record: &FinalityRecord) -> Result<(), DbError> {
        for block in &record.blocks {
            self.store.insert_validated(block.clone())?;
        }
        self.store.index_qc(record.tip_qc.clone())?;
        let ids: Vec<BlockId> = record.blocks.iter().map(ValidatedBlock::id).collect();
        self.store.finalize(commit, &ids, record.proof())
    }

    fn apply(&mut self, effect: Effect) -> Result<(), NodeError> {
        match effect {
            Effect::Send { to, msg } => {
                let _ = self.transport.send(&to, &msg);
            }
            Effect::Broadcast(msg) => {
                let _ = self.transport.broadcast(&msg);
            }
            Effect::FetchAncestors {
                fetch,
                block_id,
                max,
            } => self.fetch(fetch, SyncKind::Ancestors { block_id, max }),
            Effect::FetchCommitted {
                fetch,
                from_height,
                max,
            } => {
                self.status.range_fetches += 1;
                self.fetch(fetch, SyncKind::Committed { from_height, max });
            }
            Effect::ServeCommitted { to, request } => {
                let response = serve_committed(&self.store, &request, self.genesis.limits());
                if !response.blocks.is_empty() {
                    self.status.ranges_served += 1;
                }
                let _ = self
                    .transport
                    .send(&to, &ConsensusMsg::SyncResponse(response));
            }
            Effect::RequestBatch { request, .. } => {
                self.pending
                    .push_back(Input::BatchReady(request, self.empty.clone()));
            }
            Effect::ArmTimer { timer, duration_ms } => {
                self.timers
                    .insert(timer, Instant::now() + Duration::from_millis(duration_ms));
            }
            Effect::CancelTimer(timer) => {
                self.timers.remove(&timer);
            }
            Effect::PersistSafety { intent, record } => {
                let input = if let Ok(sequence) = self.journal.append(record) {
                    Input::SafetyPersisted(intent, sequence)
                } else {
                    self.status.journal_failed = true;
                    Input::SafetyPersistFailed(intent)
                };
                self.pending.push_back(input);
            }
            Effect::SignAuthorized(durable) => {
                let signature = durable.sign_with(self.signer);
                self.pending
                    .push_back(Input::SignatureReady(durable.id(), signature));
            }
            Effect::PersistFinality { commit, record } => {
                // A storage failure stops the node: it never acknowledges
                // finality that is not durable.
                self.write_finality(commit, &record)?;
                self.pending.push_back(Input::FinalityPersisted(commit));
            }
            Effect::ApplyCommitted { commit, blocks } => {
                let mut last = None;
                for block in &blocks {
                    let result = self
                        .executor
                        .apply_committed(block)
                        .map_err(|e| NodeError::Execution(e.to_string()))?;
                    self.status.state_root = Some(result.state_root);
                    last = Some(result);
                }
                if let Some(result) = last {
                    self.pending
                        .push_back(Input::ExecutionApplied(commit, result));
                }
            }
            Effect::Halted(_) => self.status.halted = true,
        }
        Ok(())
    }
}
