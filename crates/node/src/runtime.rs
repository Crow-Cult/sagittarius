//! The node runtime (D-82): one reducer on a Tokio task, with its effects
//! executed over the transport, the safety journal, the block store, the toy
//! executor, and timers.
//!
//! Start-up follows D-85: lock the data directory, recover the safety rules
//! from the journal (every certificate verified again), open the block store
//! (its tip checked against the tip's commit proof), rebuild the executor by
//! replaying finalized blocks through anchored ranges, root the reducer at
//! the store's tip, start the transport, and feed `Start`.
//!
//! Before that, a node far behind its peers' newest certified checkpoint
//! fetches it and makes it its finalized base (D-130). After executing each
//! certified height it signs and sends its state root, and assembles the
//! certificates others' votes form (D-127); its own root disagreeing with a
//! certificate stops it.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use sagittarius_config::ValidatedGenesis;
use sagittarius_consensus::{
    Certified, ConsensusState, Effect, Engine, FinalityRecord, Input, StateCertifier, TreeLimits,
    WINDOW, serve_committed,
};
use sagittarius_crypto::{Blake3Hasher, CachedVerifier, Ed25519Signer, Ed25519Verifier};
use sagittarius_mempool::{Mempool, MempoolLimits, TxState};
use sagittarius_network::{
    Config as NetConfig, FrameLimits, Identity, Inbound, Local, NoiseKeys, Transport,
};
use sagittarius_pacemaker::LeaderSchedule;
use sagittarius_safety::{SafetyConfig, SafetyRecord, SafetyRules};
use sagittarius_storage::journal::COMPACT_AT;
use sagittarius_storage::{BlockDb, DataDir, DbError, DirError, Journal, JournalError};
use sagittarius_types::{
    BlockId, BlockStore, COMMITMENT_LTHASH, CommitId, ConsensusMsg, Digest, Encode, EpochNumber,
    ExecutionResult, Executor, ExecutorSnapshot, FetchId, Height, InlinePayload, Millis, ParentRef,
    Payload, RequestId, Round, SafetyJournal, StateCertificate, StateClaim, StateVote, SyncKind,
    SyncRequest, TimerId, Transaction, TxId, ValidatedBlock, ValidatorId, ValidatorSet, account_id,
    decode_exact_with, is_certified_height,
};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep_until};

use crate::api::{self, ApiRequest, Lookup, Submitted};
use crate::fetch::Fetches;

/// Blocks replayed per anchored read at start-up.
const REPLAY_CHUNK: u64 = 64;
/// Committed transactions remembered for `GET /tx/{id}` (D-88).
const COMMIT_INDEX: usize = 100_000;
/// Finalized blocks between executor checkpoints (D-100).
pub const CHECKPOINT_EVERY: u64 = 1_000;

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
    /// Where the submission endpoint listens (D-88); `None` disables it.
    pub api: Option<SocketAddr>,
    pub mempool: MempoolLimits,
    /// Write an executor snapshot after every finalized height divisible by
    /// this (D-100); 0 disables checkpoints. A multiple of
    /// `CERTIFY_EVERY` makes every checkpoint certified (D-128).
    pub checkpoint_every: u64,
    /// D-130: at start-up, sync from a peer's certified checkpoint more than
    /// this many blocks above the local tip; 0 disables.
    pub snapshot_sync_gap: u64,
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
            api: Some(SocketAddr::from(([127, 0, 0, 1], 0))),
            mempool: MempoolLimits::DEFAULT,
            checkpoint_every: CHECKPOINT_EVERY,
            snapshot_sync_gap: CHECKPOINT_EVERY,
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
    /// Height of the executor snapshot restored at start-up, 0 if none
    /// (D-100); replay began above it.
    pub checkpoint: u64,
    /// Executor snapshots written since start.
    pub checkpoints_written: u64,
    pub range_fetches: u64,
    pub ranges_served: u64,
    pub fetches_failed: u64,
    /// Sync answers refused: not from the peer asked, or too late (D-84).
    pub sync_dropped: u64,
    pub mempool_txs: usize,
    /// D-106: signature checks answered from memory, and checks run.
    pub signature_cache_hits: u64,
    pub signature_checks: u64,
    /// D-137: checks run in batches, and batch chunks that fell back to
    /// single checks because a signature in them was bad.
    pub signature_batched: u64,
    pub signature_fallbacks: u64,
    /// D-146: gossiped entries that did not decode or verify, peers muted
    /// for them, and gossip messages dropped.
    pub gossip_bad_entries: u64,
    pub gossip_mutes: u64,
    pub gossip_dropped: u64,
    pub mempool_bytes: usize,
    /// Transactions admitted from this node's clients, and from gossip.
    pub txs_submitted: u64,
    pub txs_gossiped_in: u64,
    /// Transactions executed in finalized blocks since start.
    pub txs_committed: u64,
    /// Finality batches persisted since start.
    pub commits: u64,
    /// The epoch this node's consensus runs (D-165).
    pub epoch: u64,
    pub proposals_sent: u64,
    pub timeouts_sent: u64,
    pub peers_connected: usize,
    /// Frames dropped on full peer queues (D-77).
    pub queue_dropped: u64,
    /// D-127: the highest height with a state certificate, and certificates
    /// formed since start.
    pub certified: u64,
    pub state_certs: u64,
    /// D-130: the certified checkpoint height this node synced from at
    /// start-up, 0 if none.
    pub synced_from: u64,
}

/// A running node.
pub struct NodeHandle {
    pub id: ValidatorId,
    pub local_addr: SocketAddr,
    /// The submission endpoint's address, if enabled (D-88).
    pub api_addr: Option<SocketAddr>,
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

    /// Returns once the node has stopped on its own (after an error); the
    /// result is then available from [`Self::stop`].
    pub async fn closed(&mut self) {
        let _ = self.status.wait_for(|_| false).await;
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
        Ok((id, local_addr, api_addr)) => Ok(NodeHandle {
            id,
            local_addr,
            api_addr,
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

/// One epoch's leader schedule (D-13): its set and that set's hash (D-165).
#[derive(Clone, Debug)]
struct EpochLeaders {
    set: ValidatorSet,
    set_hash: Digest,
}

impl EpochLeaders {
    fn of(set: &ValidatorSet) -> Self {
        Self {
            set: set.clone(),
            set_hash: sagittarius_crypto::validator_set_hash(set),
        }
    }
}

impl LeaderSchedule for EpochLeaders {
    fn leader(&self, view: Round) -> ValidatorId {
        sagittarius_crypto::leader(&self.set, &self.set_hash, view).id()
    }

    fn leader_among(&self, view: Round, eligible: &[bool]) -> Option<ValidatorId> {
        sagittarius_crypto::leader_among(&self.set, &self.set_hash, view, eligible)
            .map(sagittarius_types::Validator::id)
    }
}

type Validator = sagittarius_types::BlockValidator<Blake3Hasher, Ed25519Verifier>;
type Eng = Engine<Blake3Hasher, Ed25519Verifier, EpochLeaders>;

/// Messages for the next epoch kept until this node starts it (D-165).
const NEXT_EPOCH_BUFFER: usize = 1_024;
/// The executor genesis names (D-123).
type Exec = sagittarius_config::AppExecutor<Blake3Hasher, CachedVerifier>;

/// The receipt tag of a bad signature, the same in both applications (D-61,
/// D-124).
const RECEIPT_BAD_SIGNATURE: u8 = 3;

/// Whether a receipt advanced its sender's nonce: applied (`0`), or a
/// correctly signed and sequenced body that does not decode (`4`). At most
/// one copy of a transaction can do that, so its receipt is final (D-148).
fn took_effect(receipt: &[u8]) -> bool {
    matches!(receipt.first(), Some(0 | 4))
}

/// What start-up recovered (D-85).
/// Recently committed transactions: height and receipt (D-88), bounded.
/// D-148: a transaction ID covers sender, nonce and body but not the
/// signature, so several entries can share one. The index keeps the receipt
/// of the copy that took effect, else the first correctly signed copy's;
/// entries whose signature fails are not indexed, since their receipt says
/// nothing about the transaction its ID names.
#[derive(Default)]
struct CommitIndex {
    /// Height, block time (from version 2) and receipt.
    txs: BTreeMap<TxId, (u64, Option<u64>, Vec<u8>)>,
    order: VecDeque<TxId>,
    /// D-133: recent fills, from exchange receipts.
    trades: sagittarius_orderbook::TradeLog,
}

impl CommitIndex {
    /// Indexes `block`'s transactions with their receipts; returns their
    /// senders.
    fn add(
        &mut self,
        block: &ValidatedBlock,
        result: &ExecutionResult,
        genesis: &ValidatedGenesis,
    ) -> (BTreeSet<sagittarius_types::AccountId>, Vec<TxId>) {
        let mut senders = BTreeSet::new();
        let mut ids = Vec::new();
        let exchange = matches!(
            genesis.application(),
            sagittarius_config::Application::Exchange(_)
        );
        let time = block.timestamp().map(Millis::get);
        for (index, (entry, receipt)) in block
            .payload()
            .transactions()
            .iter()
            .zip(&result.receipts)
            .enumerate()
        {
            let Some(Ok(tx)) = Transaction::entry_body(entry, genesis.context())
                .map(|bytes| Transaction::decode_entry(bytes, genesis.limits()))
            else {
                continue;
            };
            if receipt.first() == Some(&RECEIPT_BAD_SIGNATURE) {
                continue;
            }
            let id = tx.id(&Blake3Hasher, genesis.context());
            let sender = account_id(&Blake3Hasher, &tx.sender);
            senders.insert(sender);
            if exchange
                && let Ok(sagittarius_orderbook::ExchangeReceipt::Applied(results)) =
                    sagittarius_orderbook::ExchangeReceipt::from_bytes(receipt)
                && let Ok(body) = sagittarius_orderbook::Body::decode(&tx.body)
            {
                self.trades.record(
                    block.height().get(),
                    time,
                    u32::try_from(index).unwrap_or(u32::MAX),
                    sender,
                    &body.actions,
                    &results,
                );
            }
            ids.push(id);
            match self.txs.get_mut(&id) {
                None => {
                    self.txs
                        .insert(id, (block.height().get(), time, receipt.clone()));
                    self.order.push_back(id);
                }
                Some(kept) if took_effect(receipt) && !took_effect(&kept.2) => {
                    *kept = (block.height().get(), time, receipt.clone());
                }
                Some(_) => {}
            }
        }
        while self.order.len() > COMMIT_INDEX {
            if let Some(old) = self.order.pop_front() {
                self.txs.remove(&old);
            }
        }
        (senders, ids)
    }
}

struct Boot {
    engine: Eng,
    index: CommitIndex,
    dir: DataDir,
    journal: Journal<SafetyRecord>,
    store: BlockDb<Blake3Hasher, Ed25519Verifier>,
    executor: Exec,
    state: ConsensusState,
    last_result: Option<ExecutionResult>,
    replayed: u64,
    checkpoint: Height,
}

fn boot(
    spec: &NodeSpec,
    genesis: &ValidatedGenesis,
    verifier: Ed25519Verifier,
    signatures: &CachedVerifier,
    me: ValidatorId,
) -> Result<Boot, NodeError> {
    let dir = DataDir::open(&spec.data_dir, genesis.context())?;
    let journal = dir.journal(SafetyRecord::from_bytes, spec.compact_at)?;
    let mut store = BlockDb::open(&dir.blocks_path(), genesis.block_validator(&verifier))?;
    let (tip, tip_id) = store.finalized_tip()?;
    let mut executor = Exec::new(genesis, Blake3Hasher, signatures.clone());
    let mut committed = ParentRef::genesis(genesis.genesis_id());
    let mut index = CommitIndex::default();
    let mut last_result = None;
    let mut replayed = 0;
    let checkpoint = restore_checkpoint(&store, &mut executor, tip)?;
    if let Some((block, result)) = &checkpoint {
        committed = block.as_parent();
        last_result = Some(result.clone());
    }
    let checkpoint = checkpoint.map_or(Height::ZERO, |(b, _)| b.height());
    let mut from = checkpoint.get() + 1;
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
            index.add(&block, &result, genesis);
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
    // D-103: the root's activity, from the last finalized blocks.
    let recent = if tip.get() == 0 {
        Vec::new()
    } else {
        let from = tip.get().saturating_sub(WINDOW - 1).max(1);
        store
            .finalized_range(Height::new(from), tip)?
            .ok_or_else(|| NodeError::Recovery(format!("finalized blocks {from}..={tip}")))?
    };
    // D-165: a crash after the closing block executed but before the next
    // epoch was recorded: begin it now.
    if store.validator().boundary() == Some(committed.height)
        && let Some(system) = executor.system()
    {
        store.begin_epoch(system.next_validators().to_vec())?;
    }
    let validator = store.validator().clone();
    let set = validator.certs().set();
    let config =
        SafetyConfig::new(*genesis.context(), set, me).map_err(|_| NodeError::NotAValidator)?;
    let recovered = SafetyRules::recover(config, validator.certs(), &journal.recover()?)
        .map_err(|e| NodeError::Recovery(format!("safety journal: {e}")))?;
    // The epoch's root ranks as view 0 for its children (D-166), and the
    // reputation window starts with the epoch (D-151 B3).
    if committed.id == validator.certs().root() {
        committed.round = Round::ZERO;
    }
    let recent: Vec<ValidatedBlock> = recent
        .into_iter()
        .filter(|b| b.header().epoch == set.epoch())
        .collect();
    let state = ConsensusState::for_epoch(
        recovered,
        validator.certs().root_certificate(),
        committed,
        *genesis.timing(),
        TreeLimits::for_protocol(genesis.limits()),
    )
    .map_err(|e| NodeError::Recovery(e.to_string()))?
    .with_recent_chain(&recent);
    let engine = Engine::new(&validator, EpochLeaders::of(set));
    Ok(Boot {
        engine,
        index,
        dir,
        journal,
        store,
        executor,
        state,
        last_result,
        replayed,
        checkpoint,
    })
}

/// D-100: restores the newest stored executor snapshot that is for the
/// finalized block at its height and whose root recomputes; a snapshot that
/// fails is logged and the next older one tried. `None` means replay from
/// genesis.
fn restore_checkpoint(
    store: &BlockDb<Blake3Hasher, Ed25519Verifier>,
    executor: &mut Exec,
    tip: Height,
) -> Result<Option<(ValidatedBlock, ExecutionResult)>, NodeError> {
    for (height, bytes) in store.snapshots()? {
        let refuse = |why: &str| {
            tracing::warn!(
                height = height.get(),
                reason = why,
                "executor snapshot refused"
            );
        };
        let Ok(snapshot) = ExecutorSnapshot::from_bytes(&bytes) else {
            refuse("does not decode");
            continue;
        };
        if snapshot.height != height || height > tip {
            refuse("not at a finalized height");
            continue;
        }
        let Some(block) = store
            .finalized_range(height, height)?
            .and_then(|mut b| b.pop())
            .filter(|b| b.id() == snapshot.block_id)
        else {
            refuse("not the finalized block at its height");
            continue;
        };
        if let Err(e) = executor.restore(&snapshot) {
            refuse(&e.to_string());
            continue;
        }
        let result = executor
            .apply_committed(&block)
            .map_err(|e| NodeError::Execution(e.to_string()))?;
        return Ok(Some((block, result)));
    }
    Ok(None)
}

/// The authenticated transport for validator `me` (D-75, D-77).
async fn start_transport(
    spec: &NodeSpec,
    genesis: &ValidatedGenesis,
    me: ValidatorId,
) -> Result<(Transport, mpsc::Receiver<Inbound>), NodeError> {
    let local = Local {
        context: *genesis.context(),
        set: genesis.validator_set().clone(),
        keys: spec.noise.clone(),
        identity: Identity::sign(&*spec.signer, genesis.context(), &spec.noise.public),
        limits: FrameLimits::new(genesis.wire()),
    };
    let mut net = NetConfig::new(me, spec.listen);
    net.peers.clone_from(&spec.peers);
    (net.backoff_min, net.backoff_max) = spec.backoff;
    Transport::start(local, net)
        .await
        .map_err(NodeError::Transport)
}

#[allow(clippy::too_many_lines)] // start-up, in order (D-85, D-130)
async fn run(
    spec: NodeSpec,
    ready: oneshot::Sender<(ValidatorId, SocketAddr, Option<SocketAddr>)>,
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
    // D-106: one signature memory for the mempool and the executor.
    let signatures = CachedVerifier::default();
    let (transport, mut inbox) = start_transport(&spec, genesis, me).await?;
    // D-130: far behind a certified checkpoint, start from it.
    let synced =
        crate::checkpoint_sync::at_start(&spec, genesis, &transport, &mut inbox, me).await?;
    let boot = boot(&spec, genesis, verifier, &signatures, me)?;
    let pre = crate::preverify::Preverify::new(genesis, signatures.clone());

    // D-107: gossiped and proposed transactions are checked off the loop.
    let mut inbox = crate::preverify::stage(inbox, pre.clone());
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
    let (api_tx, mut api_rx) = mpsc::channel(256);
    let api = match spec.api {
        Some(addr) => Some(
            api::serve(addr, api_tx, status.subscribe(), stop.clone(), pre.clone())
                .await
                .map_err(NodeError::Transport)?,
        ),
        None => None,
    };
    let mempool = Mempool::new(
        Blake3Hasher,
        signatures.clone(),
        *genesis.context(),
        *genesis.limits(),
        spec.mempool,
    );

    let epoch = boot.store.epoch().get();
    let mut rt = Runtime {
        engine: boot.engine,
        retired: false,
        next_epoch: VecDeque::new(),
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
        mempool,
        signatures,
        pre,
        outgoing: Vec::new(),
        gossip_at: None,
        committed: boot.index,
        samples: crate::samples::Samples::default(),
        checkpoint_every: spec.checkpoint_every,
        me,
        certifier: StateCertifier::new(),
        status: Status {
            replayed: boot.replayed,
            checkpoint: boot.checkpoint.get(),
            state_root: boot.last_result.map(|r| r.state_root),
            synced_from: synced.map_or(0, Height::get),
            epoch,
            ..Status::default()
        },
        _dir: boot.dir,
    };
    rt.adopt_stored_certificate();
    tracing::info!(
        validator = %me,
        listen = %local_addr,
        api = %api.as_ref().map_or_else(|| "off".to_owned(), |(a, _)| a.to_string()),
        finalized = rt.state.committed().height.get(),
        replayed = rt.status.replayed,
        checkpoint = rt.status.checkpoint,
        last_voted = rt.state.safety().durable().last_voted_view().get(),
        locked = rt.state.safety().durable().locked_qc().view().get(),
        "recovered and started"
    );
    if ready
        .send((me, local_addr, api.as_ref().map(|(a, _)| *a)))
        .is_err()
    {
        return Ok(());
    }
    let result = rt.serve(&mut inbox, &mut api_rx, &mut stop, &status).await;
    if let Some((_, task)) = api {
        task.abort();
    }
    rt.transport.shutdown().await;
    result
}

struct Runtime<'a> {
    /// This epoch's reducer collaborators (D-165).
    engine: Eng,
    /// Not a member of the current epoch's set: consensus stopped here
    /// (followers come with E6.4's second part).
    retired: bool,
    /// Messages for the next epoch, until this node starts it.
    next_epoch: VecDeque<Inbound>,
    genesis: &'a ValidatedGenesis,
    signer: &'a Ed25519Signer,
    state: ConsensusState,
    journal: Journal<SafetyRecord>,
    store: BlockDb<Blake3Hasher, Ed25519Verifier>,
    executor: Exec,
    transport: Transport,
    /// Every other validator, sorted.
    peers: Vec<ValidatorId>,
    fetches: Fetches,
    timers: BTreeMap<TimerId, Instant>,
    pending: VecDeque<Input>,
    /// The payload proposed when the mempool's batch does not validate.
    empty: InlinePayload,
    mempool: Mempool<Blake3Hasher, CachedVerifier>,
    /// D-106: the signature memory, for its counters.
    signatures: CachedVerifier,
    /// D-107, D-146: checks off the loop, and the gossip gate's counters.
    pre: crate::preverify::Preverify,
    /// Admitted from clients, not yet gossiped (D-87).
    outgoing: Vec<Vec<u8>>,
    gossip_at: Option<Instant>,
    /// Recently committed transactions, also those replayed at start.
    committed: CommitIndex,
    /// Latency samples for the baseline (D-97).
    samples: crate::samples::Samples,
    status: Status,
    /// D-100: checkpoint interval in finalized blocks; 0 disables.
    checkpoint_every: u64,
    /// D-127: this validator, and the state certificates it assembles.
    me: ValidatorId,
    certifier: StateCertifier,
    /// Held for the node's lifetime: the lock on the data directory.
    _dir: DataDir,
}

impl Runtime<'_> {
    async fn serve(
        &mut self,
        inbox: &mut mpsc::Receiver<Inbound>,
        api: &mut mpsc::Receiver<ApiRequest>,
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
                    Some(inbound) => self.receive(inbound)?,
                    None => return Ok(()),
                },
                Some(request) = api.recv() => self.request(request),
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
            // D-146: a proposal's transactions are checked off the loop
            // once the tree has accepted the block (right leader, valid
            // signature, known parent), not before.
            let proposed = match &input {
                Input::Message {
                    msg: ConsensusMsg::Proposal(p),
                    ..
                } => Some(p.block.header.id(&Blake3Hasher, self.genesis.context()))
                    .filter(|id| self.state.tree().get(id).is_none()),
                _ => None,
            };
            for effect in self.engine.step(&mut self.state, input) {
                self.apply(effect)?;
            }
            if let Some(block) = proposed.and_then(|id| self.state.tree().get(&id)) {
                let entries = block.payload().transactions().to_vec();
                if !entries.is_empty() {
                    let pre = self.pre.clone();
                    tokio::spawn(async move {
                        let _ = pre.warm_off_loop(entries).await;
                    });
                }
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
        s.last_voted = safety.last_voted_view();
        s.locked_view = safety.locked_qc().view();
        s.applied = self.executor.applied_height();
        s.fetches_failed = self.fetches.failed;
        s.sync_dropped = self.fetches.dropped;
        s.mempool_txs = self.mempool.len();
        let cache = self.signatures.stats();
        s.signature_cache_hits = cache.hits;
        s.signature_checks = cache.misses;
        s.signature_batched = cache.batched;
        s.signature_fallbacks = cache.fallbacks;
        let gossip = self.pre.gossip_stats();
        s.gossip_bad_entries = gossip.bad_entries;
        s.gossip_mutes = gossip.mutes;
        s.gossip_dropped = gossip.dropped;
        s.mempool_bytes = self.mempool.bytes();
        let (mut connected, mut dropped) = (0, 0);
        for peer in &self.peers {
            if let Some(stats) = self.transport.stats(peer) {
                connected += usize::from(stats.connected);
                dropped += stats.dropped;
            }
        }
        if connected != s.peers_connected {
            tracing::info!(peers = connected, of = self.peers.len(), "peers connected");
        }
        s.peers_connected = connected;
        s.queue_dropped = dropped;
        let view = self.state.current_view();
        self.samples.in_view(view);
        if view != s.view {
            tracing::debug!(
                view = view.get(),
                leader = %self.engine.leaders().leader(view),
                "entered view"
            );
        }
        s.view = view;
        status.send_replace(s.clone());
    }

    fn next_wake(&self) -> Option<Instant> {
        [
            self.timers.values().min().copied(),
            self.fetches.next_deadline(),
            self.gossip_at,
        ]
        .into_iter()
        .flatten()
        .min()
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
            tracing::debug!(fetch = fetch.get(), "fetch failed");
            self.pending.push_back(Input::FetchFailed(fetch));
        }
        if self.gossip_at.is_some_and(|at| at <= now) {
            self.gossip_at = None;
            self.gossip();
        }
    }

    /// D-87: sends transactions admitted from clients to every validator,
    /// in batches within the payload limits.
    fn gossip(&mut self) {
        let limits = self.genesis.limits();
        let mut batch: Vec<Vec<u8>> = Vec::new();
        let mut bytes = 0u64;
        for tx in std::mem::take(&mut self.outgoing) {
            let full = batch.len() as u64 >= u64::from(limits.max_block_txs)
                || bytes + tx.len() as u64 > u64::from(limits.max_payload_bytes);
            if full && !batch.is_empty() {
                let send = std::mem::take(&mut batch);
                let _ = self
                    .transport
                    .broadcast(&ConsensusMsg::Transactions(Payload::new(send)));
                bytes = 0;
            }
            bytes += tx.len() as u64;
            batch.push(tx);
        }
        if !batch.is_empty() {
            let _ = self
                .transport
                .broadcast(&ConsensusMsg::Transactions(Payload::new(batch)));
        }
    }

    /// Admits a transaction; one from a client is queued for gossip.
    fn admit(&mut self, bytes: &[u8], from_client: bool) -> Submitted {
        let executor = &self.executor;
        let nonces = |a: &sagittarius_types::AccountId| executor.nonce(a);
        match self.mempool.admit(bytes, &nonces) {
            Ok(a) => {
                if a.fresh {
                    if from_client {
                        self.status.txs_submitted += 1;
                        self.samples.admitted(a.id);
                        self.outgoing.push(bytes.to_vec());
                        if self.gossip_at.is_none() {
                            self.gossip_at = Some(Instant::now() + self.delta() / 2);
                        }
                    } else {
                        self.status.txs_gossiped_in += 1;
                    }
                }
                Submitted::Admitted {
                    id: a.id,
                    fresh: a.fresh,
                }
            }
            Err(e) => Submitted::Rejected {
                retry: matches!(
                    e,
                    sagittarius_mempool::Rejection::TooFarAhead { .. }
                        | sagittarius_mempool::Rejection::SenderFull
                        | sagittarius_mempool::Rejection::PoolFull
                ),
                reason: e.to_string(),
            },
        }
    }

    fn request(&mut self, request: ApiRequest) {
        match request {
            ApiRequest::Submit { bytes, reply } => {
                let _ = reply.send(self.admit(&bytes, true));
            }
            ApiRequest::SubmitMany { txs, reply } => {
                let results = txs.iter().map(|tx| self.admit(tx, true)).collect();
                let _ = reply.send(results);
            }
            ApiRequest::Samples { drain, reply } => {
                let _ = reply.send(self.samples.to_json());
                if drain {
                    self.samples.drain();
                }
            }
            ApiRequest::Block { height, reply } => {
                let _ = reply.send(self.store.finalized_at(Height::new(height)).ok().flatten());
            }
            ApiRequest::Read { read, reply } => {
                let view = crate::reads::View {
                    exchange: self.executor.exchange(),
                    trades: &self.committed.trades,
                    height: self.executor.applied_height().get(),
                    state_root: self.executor.last_result().map(|r| r.state_root),
                    certified: self.status.certified,
                };
                let _ = reply.send(crate::reads::answer(&view, &read));
            }
            ApiRequest::Certificate { height, reply } => {
                let _ = reply.send(self.store.state_cert(Height::new(height)).ok().flatten());
            }
            ApiRequest::Lookup { id, reply } => {
                let answer = if let Some((height, time, receipt)) = self.committed.txs.get(&id) {
                    Lookup::Committed {
                        height: *height,
                        time: *time,
                        receipt: receipt.clone(),
                    }
                } else {
                    match self.mempool.state(&id) {
                        Some(TxState::Pending) => Lookup::Pending { in_flight: false },
                        Some(TxState::InFlight(_)) => Lookup::Pending { in_flight: true },
                        None => Lookup::Unknown,
                    }
                };
                let _ = reply.send(answer);
            }
        }
    }

    /// After execution: index the block's transactions and their receipts,
    /// and advance their senders' nonces in the mempool.
    fn record_committed(&mut self, block: &ValidatedBlock, result: &ExecutionResult) {
        let (senders, ids) = self.committed.add(block, result, self.genesis);
        for id in &ids {
            self.samples.executed(id);
        }
        self.status.txs_committed += block.payload().transactions().len() as u64;
        let executor = &self.executor;
        self.mempool
            .committed(senders.into_iter().map(|a| (a, executor.nonce(&a))));
    }

    /// D-100: after the finalized block at a multiple of the checkpoint
    /// interval, stores the executor's snapshot in one durable transaction.
    /// A store failure stops the node, as for finality.
    fn checkpoint(&mut self, height: Height) -> Result<(), NodeError> {
        let every = self.checkpoint_every;
        if every == 0 || !height.get().is_multiple_of(every) {
            return Ok(());
        }
        let Some(snapshot) = self.executor.snapshot() else {
            return Ok(());
        };
        let started = Instant::now();
        if let Err(e) = self.store.put_snapshot(height, &snapshot.to_bytes()) {
            tracing::error!(error = %e, "block store failed writing a checkpoint: stopping");
            return Err(e.into());
        }
        self.status.checkpoints_written += 1;
        tracing::info!(
            height = height.get(),
            bytes = snapshot.state.len(),
            ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            "checkpoint written"
        );
        Ok(())
    }

    /// D-84: a sync answer reaches the reducer only from the peer asked.
    /// State votes and checkpoint requests are handled here (D-127, D-130).
    fn receive(&mut self, inbound: Inbound) -> Result<(), NodeError> {
        // D-151 B3: consensus messages count only in their own epoch; the
        // next epoch's wait until this node starts it.
        if let Some(epoch) = inbound.msg.epoch() {
            let current = self.state_epoch();
            if self.retired || epoch < current {
                return Ok(());
            }
            if epoch > current {
                // A later epoch's message also tells the current reducer
                // that its epoch closed: it syncs up to its boundary.
                self.pending.push_back(Input::Message {
                    from: inbound.from,
                    msg: inbound.msg.clone(),
                    now: wall_clock(),
                });
                if epoch.get() == current.get() + 1 && self.next_epoch.len() < NEXT_EPOCH_BUFFER {
                    self.next_epoch.push_back(inbound);
                }
                return Ok(());
            }
        }
        let from = inbound.from;
        let msg = inbound.msg;
        match &msg {
            // D-87: admitted by the same rules, never forwarded again.
            ConsensusMsg::Transactions(payload) => {
                for tx in &payload.transactions {
                    self.admit(tx, false);
                }
                return Ok(());
            }
            ConsensusMsg::StateVote(vote) => return self.on_state_vote(vote),
            ConsensusMsg::SnapshotRequest(request) => {
                let response = crate::checkpoint_sync::offer(&self.store, self.genesis, request);
                if response.offer.is_some() {
                    tracing::info!(to = %from, "serving a certified checkpoint");
                }
                let _ = self
                    .transport
                    .send(&from, &ConsensusMsg::SnapshotResponse(response));
                return Ok(());
            }
            ConsensusMsg::SnapshotResponse(_) => return Ok(()),
            ConsensusMsg::Proposal(p) => self.mempool.observe_proposal(
                p.block.payload.transactions.iter().map(Vec::as_slice),
                p.block.header.round,
            ),
            _ => {}
        }
        if let ConsensusMsg::SyncResponse(r) = &msg
            && !self.fetches.answer(FetchId::new(r.request_id.get()), from)
        {
            return Ok(());
        }
        self.pending.push_back(Input::Message {
            from,
            msg,
            now: wall_clock(),
        });
        Ok(())
    }

    /// D-127: after executing a certified height, sign the state root, send
    /// it to every validator, and count it towards the certificate.
    fn certify_own(
        &mut self,
        block: &ValidatedBlock,
        result: &ExecutionResult,
    ) -> Result<(), NodeError> {
        if !is_certified_height(block.height()) {
            return Ok(());
        }
        let claim = StateClaim {
            height: block.height(),
            block_id: block.id(),
            commitment: COMMITMENT_LTHASH,
            state_root: result.state_root,
            // D-152: the set execution chose for the next epoch.
            next_set_hash: self.executor.boundary_set_hash(block.height()),
        };
        // D-151 B3: signed by the block's epoch's validators.
        let epoch = block.header().epoch;
        if self
            .store_validator(epoch)
            .is_none_or(|v| v.certs().set().index_of(&self.me).is_none())
        {
            return Ok(());
        }
        let vote = StateVote::sign(self.signer, *self.genesis.context(), epoch, claim, self.me);
        let _ = self.transport.broadcast(&ConsensusMsg::StateVote(vote));
        let outcome = self.certifier.own(claim);
        self.on_certified(outcome)?;
        self.on_state_vote(&vote)
    }

    /// The validator of `epoch` as the store records it (D-165).
    fn store_validator(&self, epoch: EpochNumber) -> Option<Validator> {
        self.store.validator_of(epoch).cloned()
    }

    fn on_state_vote(&mut self, vote: &StateVote) -> Result<(), NodeError> {
        // D-151 B3: each epoch's state votes verify under its own set.
        let Some(validator) = self.store_validator(vote.epoch) else {
            return Ok(());
        };
        let certs = validator.certs();
        let Ok(verified) = certs.verify_state_vote(vote) else {
            return Ok(());
        };
        let outcome = self
            .certifier
            .add(certs, verified, self.executor.applied_height());
        self.on_certified(outcome)
    }

    fn on_certified(&mut self, outcome: Certified) -> Result<(), NodeError> {
        match outcome {
            Certified::Nothing => Ok(()),
            Certified::Formed(cert) => {
                let height = cert.claim().height;
                self.store
                    .put_state_cert(height, &cert.cert().to_canonical_bytes())?;
                self.status.certified = self.status.certified.max(height.get());
                self.status.state_certs += 1;
                tracing::debug!(height = height.get(), "state certified");
                Ok(())
            }
            Certified::Diverged { ours, certified } => {
                tracing::error!(
                    height = ours.height.get(),
                    ours = %ours.state_root,
                    certified = %certified.state_root,
                    "own state root differs from the certificate: stopping"
                );
                self.status.halted = true;
                Err(NodeError::Execution(format!(
                    "state root at height {} differs from its certificate",
                    ours.height
                )))
            }
        }
    }

    /// The newest stored certificate, verified, so the status and the
    /// comparison with own roots start from it.
    fn adopt_stored_certificate(&mut self) {
        let Ok(Some((height, bytes))) = self.store.latest_state_cert() else {
            return;
        };
        let cert = decode_exact_with::<StateCertificate>(&bytes, &self.genesis.wire())
            .ok()
            .and_then(|c| {
                let validator = self.store_validator(c.epoch)?;
                validator.certs().verify_state_cert(&c).ok()
            });
        if let Some(cert) = cert.filter(|c| c.claim().height == height) {
            self.status.certified = height.get();
            self.certifier.adopt(cert);
        }
    }

    /// The epoch this node's reducer runs.
    fn state_epoch(&self) -> EpochNumber {
        self.engine.validator().certs().set().epoch()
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
        // D-168: with a bridge the QC certifies a suffix block, kept only
        // in the proof.
        if record.bridge.is_empty() {
            self.store.index_qc(record.tip_qc.clone())?;
        }
        let ids: Vec<BlockId> = record.blocks.iter().map(ValidatedBlock::id).collect();
        self.store.finalize(commit, &ids, record.proof())
    }

    /// Logs and counts what is broadcast, then sends it.
    fn broadcast(&mut self, msg: &ConsensusMsg) {
        match msg {
            ConsensusMsg::Timeout(t) => {
                self.status.timeouts_sent += 1;
                self.samples.timed_out(t.timeout.view);
                tracing::info!(view = t.timeout.view.get(), "timed out");
            }
            ConsensusMsg::Proposal(p) => {
                self.status.proposals_sent += 1;
                let id = p.block.header.id(&Blake3Hasher, self.genesis.context());
                self.samples.proposed(id);
                tracing::debug!(
                    round = p.block.header.round.get(),
                    height = p.block.header.height.get(),
                    txs = p.block.payload.transactions.len(),
                    "proposed"
                );
            }
            _ => {}
        }
        let _ = self.transport.broadcast(msg);
    }

    /// Persists a finality batch; a storage failure stops the node, which
    /// never acknowledges finality that is not durable.
    fn persist_finality(
        &mut self,
        commit: CommitId,
        record: &FinalityRecord,
    ) -> Result<(), NodeError> {
        // A storage failure stops the node: it never acknowledges
        // finality that is not durable.
        if let Err(e) = self.write_finality(commit, record) {
            tracing::error!(error = %e, "block store failed: stopping");
            return Err(e.into());
        }
        self.status.commits += 1;
        for block in &record.blocks {
            self.samples.finalized(&block.id());
        }
        if let Some(tip) = record.blocks.last() {
            tracing::info!(
                height = tip.height().get(),
                blocks = record.blocks.len(),
                txs = record
                    .blocks
                    .iter()
                    .map(|b| b.payload().transactions().len())
                    .sum::<usize>(),
                "finalized"
            );
        }
        self.pending.push_back(Input::FinalityPersisted(commit));
        Ok(())
    }

    /// D-144: the payload continues the parent's chain, so the mempool
    /// needs what its uncommitted blocks already carry. A parent not yet
    /// known gives an empty ancestry: the payload may then repeat a nonce (a
    /// stale receipt), never skip one.
    fn reap_batch(&mut self, request: RequestId, parent: &BlockId, max_txs: u32, max_bytes: u32) {
        let tree = self.state.tree();
        let ancestry: Vec<&ValidatedBlock> = tree
            .commit_path(parent)
            .map(|path| path.iter().filter_map(|id| tree.get(id)).collect())
            .unwrap_or_default();
        let txs = self.mempool.reap(
            usize::try_from(max_txs).unwrap_or(usize::MAX),
            usize::try_from(max_bytes).unwrap_or(usize::MAX),
            self.state.current_view(),
            ancestry
                .iter()
                .flat_map(|b| b.payload().transactions().iter().map(Vec::as_slice)),
        );
        let payload = Payload::new(txs)
            .validate(self.genesis.limits())
            .unwrap_or_else(|_| self.empty.clone());
        self.pending
            .push_back(Input::BatchReady(request, payload, wall_clock()));
    }

    fn apply(&mut self, effect: Effect) -> Result<(), NodeError> {
        match effect {
            Effect::Send { to, msg } => {
                let _ = self.transport.send(&to, &msg);
            }
            Effect::Broadcast(msg) => self.broadcast(&msg),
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
                tracing::info!(from = from_height.get(), max, "fetching a committed range");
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
            Effect::RequestBatch {
                request,
                parent,
                max_txs,
                max_bytes,
            } => self.reap_batch(request, &parent, max_txs, max_bytes),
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
                    tracing::error!("safety journal write failed: signing stopped until restart");
                    Input::SafetyPersistFailed(intent)
                };
                self.pending.push_back(input);
            }
            Effect::SignAuthorized(durable) => {
                let signature = durable.sign_with(self.signer);
                self.pending
                    .push_back(Input::SignatureReady(durable.id(), signature));
            }
            Effect::PersistFinality { commit, record } => self.persist_finality(commit, &record)?,
            Effect::ApplyCommitted { commit, blocks } => {
                let mut last = None;
                for block in &blocks {
                    let result = self
                        .executor
                        .apply_committed(block)
                        .map_err(|e| NodeError::Execution(e.to_string()))?;
                    self.status.state_root = Some(result.state_root);
                    self.record_committed(block, &result);
                    self.checkpoint(block.height())?;
                    self.certify_own(block, &result)?;
                    last = Some(result);
                }
                if let Some(result) = last {
                    self.pending
                        .push_back(Input::ExecutionApplied(commit, result));
                }
            }
            Effect::Halted(evidence) => {
                tracing::error!(?evidence, "halted on conflicting certificates (H1)");
                self.status.halted = true;
            }
            Effect::EpochClosed { closing } => self.next_epoch(closing)?,
        }
        Ok(())
    }

    /// D-165: the closing block is final and executed; begin the next epoch
    /// with the set execution chose, at view 0 on the closing block.
    fn next_epoch(&mut self, closing: ParentRef) -> Result<(), NodeError> {
        if self.executor.applied_height() != closing.height {
            return Err(NodeError::Execution(format!(
                "epoch closed at {} before execution reached it",
                closing.height
            )));
        }
        let Some(system) = self.executor.system() else {
            return Err(NodeError::Execution(
                "an epoch closed without epochs".into(),
            ));
        };
        self.store.begin_epoch(system.next_validators().to_vec())?;
        let validator = self.store.validator().clone();
        let set = validator.certs().set().clone();
        // Whatever the old reducer still had queued or armed is void.
        self.pending.clear();
        self.timers.clear();
        self.fetches = Fetches::default();
        self.status.epoch = set.epoch().get();
        let Ok(config) = SafetyConfig::new(*self.genesis.context(), &set, self.me) else {
            tracing::warn!(
                epoch = set.epoch().get(),
                "not in the next epoch's set: consensus stops here"
            );
            self.retired = true;
            self.next_epoch.clear();
            return Ok(());
        };
        let recovered = SafetyRules::recover(config, validator.certs(), &self.journal.recover()?)
            .map_err(|e| NodeError::Recovery(format!("safety journal: {e}")))?;
        let root = ParentRef {
            round: Round::ZERO,
            ..closing
        };
        self.state = ConsensusState::for_epoch(
            recovered,
            validator.certs().root_certificate(),
            root,
            *self.genesis.timing(),
            TreeLimits::for_protocol(self.genesis.limits()),
        )
        .map_err(|e| NodeError::Recovery(e.to_string()))?;
        self.engine = Engine::new(&validator, EpochLeaders::of(&set));
        tracing::info!(
            epoch = set.epoch().get(),
            root = closing.height.get(),
            validators = set.len(),
            "epoch started"
        );
        self.pending.push_back(Input::Start);
        for inbound in std::mem::take(&mut self.next_epoch) {
            self.receive(inbound)?;
        }
        Ok(())
    }
}

/// The local wall clock in milliseconds since the Unix epoch (D-156): the only
/// clock reading the reducer sees, for block timestamps (D-138). A clock set
/// before 1970 reads as zero.
fn wall_clock() -> Millis {
    let since = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    Millis::new(u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
}

#[cfg(test)]
mod tests {
    use sagittarius_execution::Receipt;
    use sagittarius_testkit::{TestNetwork, signer};

    use super::*;

    /// D-148: what `/tx` keeps for one transaction ID across blocks that
    /// carry copies of it.
    #[test]
    fn the_index_keeps_the_copy_that_took_effect_and_ignores_bad_signatures() {
        let net = TestNetwork::new(&[1, 1, 1, 1]);
        let tx = |n: u64| Transaction::sign(&signer(100), net.context(), n, b"x".to_vec());
        let honest = tx(0).to_canonical_bytes();
        let mut forged = tx(0);
        forged.signature = tx(1).signature;
        let forged = forged.to_canonical_bytes();
        let id = tx(0).id(&Blake3Hasher, net.context());
        assert_eq!(
            Transaction::decode_entry(&forged, net.genesis().limits())
                .unwrap()
                .id(&Blake3Hasher, net.context()),
            id
        );
        let blocks = net.chain_of([
            vec![forged.clone()],
            vec![honest.clone()],
            vec![honest.clone()],
            vec![honest],
        ]);
        let result = |i: usize, receipt: Receipt| ExecutionResult {
            block_id: blocks[i].id(),
            height: blocks[i].height(),
            state_root: Digest::new([0; 32]),
            receipts: vec![receipt.to_bytes()],
        };
        let stale = Receipt::StaleNonce {
            expected: 1,
            got: 0,
        };
        let mut index = CommitIndex::default();
        // A Byzantine leader's copy with a bad signature: not indexed.
        let (senders, ids) =
            index.add(&blocks[0], &result(0, Receipt::BadSignature), net.genesis());
        assert!(senders.is_empty() && ids.is_empty());
        assert!(!index.txs.contains_key(&id));
        // The real one applies at height 2; later copies are stale and
        // change nothing.
        index.add(&blocks[1], &result(1, Receipt::Applied), net.genesis());
        index.add(&blocks[2], &result(2, stale), net.genesis());
        assert_eq!(index.txs[&id], (2, None, Receipt::Applied.to_bytes()));
        assert_eq!(index.order.len(), 1);

        // Without a copy that took effect, the first correctly signed one
        // stands, until one takes effect.
        let mut index = CommitIndex::default();
        let gapped = Receipt::GappedNonce {
            expected: 0,
            got: 0,
        };
        index.add(&blocks[0], &result(0, Receipt::BadSignature), net.genesis());
        index.add(&blocks[1], &result(1, gapped), net.genesis());
        index.add(&blocks[2], &result(2, stale), net.genesis());
        assert_eq!(index.txs[&id], (2, None, gapped.to_bytes()));
        index.add(&blocks[3], &result(3, Receipt::Malformed), net.genesis());
        assert_eq!(index.txs[&id], (4, None, Receipt::Malformed.to_bytes()));
        index.add(&blocks[3], &result(3, Receipt::Applied), net.genesis());
        assert_eq!(
            index.txs[&id],
            (4, None, Receipt::Malformed.to_bytes()),
            "final"
        );
        assert_eq!(index.order.len(), 1);
    }

    /// D-138: on a version 2 chain the index keeps each block's time.
    #[test]
    fn the_index_keeps_the_block_time_from_version_2() {
        let net = TestNetwork::v2(&[1, 1, 1, 1]);
        let tx = Transaction::sign(&signer(100), net.context(), 0, b"x".to_vec());
        let id = tx.id(&Blake3Hasher, net.context());
        let entry = Transaction::to_entry(&tx.to_canonical_bytes(), net.context());
        let blocks = net.chain_of([vec![entry]]);
        let time = blocks[0]
            .timestamp()
            .expect("version 2 blocks are stamped")
            .get();
        let result = ExecutionResult {
            block_id: blocks[0].id(),
            height: blocks[0].height(),
            state_root: Digest::new([0; 32]),
            receipts: vec![Receipt::Applied.to_bytes()],
        };
        let mut index = CommitIndex::default();
        let (_, ids) = index.add(&blocks[0], &result, net.genesis());
        assert_eq!(ids, vec![id]);
        assert_eq!(index.txs[&id], (1, Some(time), Receipt::Applied.to_bytes()));
    }
}
