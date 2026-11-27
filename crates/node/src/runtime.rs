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
use sagittarius_crypto::{
    Blake3Hasher, Blake3IdScheme, CachedVerifier, Ed25519Signer, Ed25519Verifier,
};
use sagittarius_execution::SetChangeOutcome;
use sagittarius_mempool::{Mempool, MempoolLimits, TxState};
use sagittarius_network::{
    Config as NetConfig, FrameLimits, Identity, Inbound, Local, NoiseKeys, Transport,
};
use sagittarius_pacemaker::LeaderSchedule;
use sagittarius_safety::{SafetyConfig, SafetyRecord, SafetyRules};
use sagittarius_storage::journal::COMPACT_AT;
use sagittarius_storage::{BlockDb, DataDir, DbError, DirError, Journal, JournalError};
use sagittarius_types::{
    BlockId, BlockStore, COMMITMENT_LTHASH, COMMITMENT_TREE, CommitId, ConsensusMsg, DecodeLimits,
    Digest, Encode, EpochNumber, ExecutionResult, Executor, ExecutorSnapshot, FetchId, Height,
    InlinePayload, Millis, ParentRef, Payload, RequestId, Round, SafetyJournal, SetChange,
    StateCertificate, StateClaim, StateVote, SyncKind, SyncRequest, SyncResponse, TimerId,
    Transaction, TxId, ValidatedBlock, ValidatorId, ValidatorIdScheme, ValidatorSet, account_id,
    commitments, decode_exact, decode_exact_with, is_certified_height,
};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep_until};

use crate::api::{self, ApiRequest, Lookup, Submitted};
use crate::fetch::Fetches;
use crate::set_change::Admission;

/// D-176: how often a node re-sends its own held set-change entries.
const SET_CHANGE_REGOSSIP: Duration = Duration::from_secs(2);

/// D-221: how often a node re-sends the evidence it holds, until each is
/// committed.
const EVIDENCE_REGOSSIP: Duration = Duration::from_secs(2);

/// D-177: how far below a range's first block its certificates reach.
const CERT_LOOKBACK: u64 = 50;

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
    /// Where to dial known nodes (D-77, D-170): validators and followers,
    /// any ID.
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
// Independent facts, each a flag the API and tests read.
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub started: bool,
    /// Finalized tip acknowledged by storage.
    pub committed: Height,
    pub committed_id: Option<BlockId>,
    pub view: Round,
    /// D-190: the on-track proposer of the view after `view`, from a block
    /// this node holds for `view` (D-102); `None` without one, and on a
    /// follower. For operators and the benchmark; no rule reads it.
    pub next_leader: Option<ValidatorId>,
    pub last_voted: Round,
    pub locked_view: Round,
    pub applied: Height,
    pub state_root: Option<Digest>,
    /// The commitment version 2 root at `applied` (D-202, D-204), on the
    /// exchange; not signed before protocol version 3 (D-203).
    pub tree_root: Option<Digest>,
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
    /// D-206: fetches of a missing epoch link.
    pub link_fetches: u64,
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
    /// The epoch this node is in (D-165).
    pub epoch: u64,
    /// Not in the epoch's set: the node follows by committed ranges and
    /// signs nothing (D-153).
    pub follower: bool,
    /// Sync and checkpoint requests not served: over the asking peer's
    /// budget (D-170).
    pub serve_refused: u64,
    /// D-173: set-change entries held for proposing since start (from
    /// operators or gossip), and entries refused by execution's checks.
    pub set_changes_admitted: u64,
    pub set_changes_refused: u64,
    /// D-177: certificates from committed ranges that did not verify.
    pub certificates_refused: u64,
    pub proposals_sent: u64,
    pub timeouts_sent: u64,
    pub peers_connected: usize,
    /// Frames dropped on full peer queues (D-77).
    pub queue_dropped: u64,
    /// D-127: the highest height with a state certificate, and certificates
    /// formed since start.
    pub certified: u64,
    pub state_certs: u64,
    /// D-203: the same for commitment 2, on protocol version 3.
    pub tree_certified: u64,
    pub tree_certs: u64,
    /// D-130: the certified checkpoint height this node synced from at
    /// start-up, 0 if none.
    pub synced_from: u64,
    /// D-221: equivocations this node caught itself, evidence admitted
    /// (its own, an operator's or gossiped), evidence held now, and
    /// evidence refused by execution's checks.
    pub evidence_detected: u64,
    pub evidence_admitted: u64,
    pub evidence_held: usize,
    pub evidence_refused: u64,
    /// D-222: registrations admitted, held now, and refused by execution's
    /// checks.
    pub registrations_admitted: u64,
    pub registrations_held: usize,
    pub registrations_refused: u64,
    /// D-221: state claims this node refused to sign because it had
    /// signed a different one for the slot; after one it signs none.
    pub claims_refused: u64,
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
/// If the data directory is locked or belongs to another chain, the journal
/// or store does not recover, or the listen address cannot be bound. A key
/// outside the set runs as a follower (D-153).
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

/// A validator's consensus for its epoch: the reducer's collaborators and
/// its state (D-165). A follower has none (D-153).
struct Consensus {
    engine: Eng,
    state: ConsensusState,
}

/// D-190: the on-track proposer (D-102) of the view after the current one,
/// with a block proposed in the current view as its parent.
fn next_on_track(c: &Consensus) -> Option<ValidatorId> {
    let view = c.state.current_view();
    let tree = c.state.tree();
    let parent = tree
        .block_ids()
        .find(|id| tree.get(id).is_some_and(|b| b.round() == view))?;
    let meta = tree.chain_meta(&parent)?;
    Some(sagittarius_consensus::reputation::on_track_leader(
        c.engine.leaders(),
        c.engine.validator().certs().set(),
        Round::new(view.get() + 1),
        &meta,
    ))
}

/// A follower's committed-range fetches (D-153): fetch IDs above this bit,
/// so they never meet the reducer's.
const FOLLOW_FETCH: u64 = 1 << 62;

/// D-153: a follower pulls committed ranges, one at a time, from its tip.
#[derive(Debug, Default)]
struct Follow {
    /// The fetch in flight.
    fetch: Option<FetchId>,
    next: u64,
    /// When to ask next, while nothing is in flight.
    poll_at: Option<Instant>,
    /// Finality batches written, for their commit IDs.
    commits: u64,
}

/// D-206: fetches of a missing epoch link: IDs above this bit, apart from
/// the reducer's and a follower's.
const LINK_FETCH: u64 = 1 << 61;

/// D-206: the lowest closed epoch whose link (D-171) this node lacks while
/// it holds the boundary block, fetched as the committed range at that
/// boundary, whose answer carries the boundary's certificates (D-177). A
/// validator that joins at a boundary can otherwise miss it for good: its
/// followed range came before the certificate formed, and the closing set's
/// votes went to the closing set (D-170).
#[derive(Debug, Default)]
struct LinkFetch {
    missing: Option<EpochNumber>,
    /// Fetches of `missing` answered without it, for the backoff.
    tries: u32,
    /// The fetch in flight.
    fetch: Option<FetchId>,
    next: u64,
    /// When to ask next, while nothing is in flight.
    at: Option<Instant>,
}

/// D-206: how long to wait before asking again for a link that `tries`
/// answers did not carry: 4Δ doubling to 256Δ.
fn link_backoff(delta: Duration, tries: u32) -> Duration {
    4 * delta * (1 << tries.clamp(1, 6))
}

/// D-170: per-peer token buckets for answering sync and checkpoint
/// requests from any node.
#[derive(Debug, Default)]
struct ServeLimits {
    peers: BTreeMap<ValidatorId, (Bucket, Bucket)>,
}

#[derive(Clone, Copy, Debug)]
struct Bucket {
    at: Instant,
    tokens: u64,
}

impl Bucket {
    fn full(now: Instant, cap: u64) -> Self {
        Self {
            at: now,
            tokens: cap,
        }
    }

    /// Takes a token, after refilling at `per_minute` up to `cap`.
    fn take(&mut self, now: Instant, per_minute: u64, cap: u64) -> bool {
        let elapsed = u64::try_from(now.duration_since(self.at).as_millis()).unwrap_or(u64::MAX);
        let refill = elapsed.saturating_mul(per_minute) / 60_000;
        if refill > 0 {
            self.tokens = self.tokens.saturating_add(refill).min(cap);
            self.at = now;
        }
        if self.tokens == 0 {
            return false;
        }
        self.tokens -= 1;
        true
    }
}

/// Sync answers per peer: 64 a second, bursts of 64; checkpoint offers: 4 a
/// minute, bursts of 2 (D-170).
const SYNCS_PER_MINUTE: u64 = 64 * 60;
const SYNC_BURST: u64 = 64;
const SNAPSHOTS_PER_MINUTE: u64 = 4;
const SNAPSHOT_BURST: u64 = 2;

impl ServeLimits {
    /// Whether `from` may have one more answer of this kind now.
    fn allow(&mut self, from: ValidatorId, snapshot: bool, now: Instant) -> bool {
        // Forget peers whose buckets are full again, so the table stays
        // small.
        if self.peers.len() > 1_024 {
            self.peers
                .retain(|_, (s, _)| now.duration_since(s.at) < Duration::from_secs(60));
        }
        let (syncs, snapshots) = self.peers.entry(from).or_insert((
            Bucket::full(now, SYNC_BURST),
            Bucket::full(now, SNAPSHOT_BURST),
        ));
        if snapshot {
            snapshots.take(now, SNAPSHOTS_PER_MINUTE, SNAPSHOT_BURST)
        } else {
            syncs.take(now, SYNCS_PER_MINUTE, SYNC_BURST)
        }
    }
}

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
    /// D-221: indexes `entry` of `block` by its ID, the first copy's
    /// receipt kept, if it is evidence (which has no lane); whether it is.
    fn add_evidence(
        &mut self,
        entry: &[u8],
        genesis: &ValidatedGenesis,
        block: &ValidatedBlock,
        receipt: &[u8],
        ids: &mut Vec<TxId>,
    ) -> bool {
        let Some((&kind, body)) = entry.split_first() else {
            return false;
        };
        if !genesis.context().is_v5() {
            return false;
        }
        // D-222: registrations too, by their IDs.
        let id = match kind {
            sagittarius_types::ENTRY_EVIDENCE => {
                decode_exact_with::<sagittarius_types::Evidence>(body, &genesis.wire())
                    .ok()
                    .map(|e| e.id(&Blake3Hasher, genesis.context()))
            }
            sagittarius_types::ENTRY_REGISTRATION => {
                decode_exact::<sagittarius_types::Registration>(body, DecodeLimits::new(0, 0))
                    .ok()
                    .map(|r| r.id(&Blake3Hasher, *genesis.context()))
            }
            _ => return false,
        };
        let Some(id) = id else {
            return true;
        };
        ids.push(id);
        if let std::collections::btree_map::Entry::Vacant(slot) = self.txs.entry(id) {
            let time = block.timestamp().map(Millis::get);
            slot.insert((block.height().get(), time, receipt.to_vec()));
            self.order.push_back(id);
        }
        true
    }

    /// Indexes `block`'s transactions with their receipts; returns their
    /// senders.
    fn add(
        &mut self,
        block: &ValidatedBlock,
        result: &ExecutionResult,
        genesis: &ValidatedGenesis,
    ) -> (
        BTreeSet<sagittarius_types::Lane>,
        BTreeSet<sagittarius_types::Lane>,
        Vec<TxId>,
    ) {
        let mut senders = BTreeSet::new();
        // D-214: an agent's lane that a committed approval or revocation
        // ends; nothing the mempool holds in it can apply any more.
        let mut ended = BTreeSet::new();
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
            if receipt.first() == Some(&RECEIPT_BAD_SIGNATURE) {
                continue;
            }
            if self.add_evidence(entry, genesis, block, receipt, &mut ids) {
                continue;
            }
            // A transaction, or (D-214) a wallet action or agent transaction:
            // its ID, lane, the account its actions are for, and its body.
            let (id, lane, sender, body) = if let Some(Ok(tx)) =
                Transaction::entry_body(entry, genesis.context())
                    .map(|bytes| Transaction::decode_entry(bytes, genesis.limits()))
            {
                let sender = account_id(&Blake3Hasher, &tx.sender);
                (
                    tx.id(&Blake3Hasher, genesis.context()),
                    sagittarius_types::Lane::Account(sender),
                    sender,
                    Some(tx.body),
                )
            } else if let Some(wallet) =
                crate::entries::WalletEntry::decode(entry, genesis.context(), genesis.limits())
            {
                let body = match &wallet {
                    crate::entries::WalletEntry::Agent(t) => Some(t.body.clone()),
                    crate::entries::WalletEntry::Action(a) => {
                        if let Some(agent) = a.op.agent()
                            && matches!(
                                sagittarius_orderbook::ExchangeReceipt::from_bytes(receipt),
                                Ok(sagittarius_orderbook::ExchangeReceipt::Wallet(
                                    sagittarius_orderbook::WalletOutcome::Approved
                                        | sagittarius_orderbook::WalletOutcome::Revoked
                                ))
                            )
                        {
                            ended.insert(sagittarius_types::Lane::Agent(wallet.account(), *agent));
                        }
                        None
                    }
                };
                (
                    wallet.id(genesis.context()),
                    wallet.lane(),
                    wallet.account(),
                    body,
                )
            } else {
                continue;
            };
            senders.insert(lane);
            if exchange
                && let Ok(sagittarius_orderbook::ExchangeReceipt::Applied(results)) =
                    sagittarius_orderbook::ExchangeReceipt::from_bytes(receipt)
                && let Some(Ok(body)) = body.as_deref().map(sagittarius_orderbook::Body::decode)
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
        (senders, ended, ids)
    }
}

struct Boot {
    consensus: Option<Consensus>,
    index: CommitIndex,
    dir: DataDir,
    journal: Journal<SafetyRecord>,
    store: BlockDb<Blake3Hasher, Ed25519Verifier>,
    executor: Exec,
    last_result: Option<ExecutionResult>,
    replayed: u64,
    checkpoint: Height,
    /// D-205: the tree at the certified heights restored or replayed.
    versions: crate::proofs::Versions,
}

/// D-205: keeps the tree at a certified height on version 3.
fn keep_version(
    versions: &mut crate::proofs::Versions,
    genesis: &ValidatedGenesis,
    executor: &Exec,
    height: Height,
) {
    if genesis.context().is_v3()
        && is_certified_height(height)
        && let Some(exchange) = executor.exchange()
    {
        versions.keep(height, exchange.tree().clone());
    }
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
    let mut versions = crate::proofs::Versions::default();
    keep_version(&mut versions, genesis, &executor, checkpoint);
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
            keep_version(&mut versions, genesis, &executor, block.height());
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
    // The epoch's root ranks as view 0 for its children (D-166), and the
    // reputation window starts with the epoch (D-151 B3).
    if committed.id == validator.certs().root() {
        committed.round = Round::ZERO;
    }
    let recent: Vec<ValidatedBlock> = recent
        .into_iter()
        .filter(|b| b.header().epoch == set.epoch())
        .collect();
    let consensus =
        consensus_for(genesis, &validator, me, &journal, committed)?.map(|(engine, state)| {
            Consensus {
                engine,
                state: state.with_recent_chain(&recent),
            }
        });
    Ok(Boot {
        consensus,
        index,
        dir,
        journal,
        store,
        executor,
        last_result,
        replayed,
        checkpoint,
        versions,
    })
}

/// D-165: the engine and reducer state of `validator`'s epoch rooted at
/// `root`, from the safety journal; `None` when `me` is not in the epoch's
/// set (a follower, D-153).
fn consensus_for(
    genesis: &ValidatedGenesis,
    validator: &Validator,
    me: ValidatorId,
    journal: &Journal<SafetyRecord>,
    root: ParentRef,
) -> Result<Option<(Eng, ConsensusState)>, NodeError> {
    let set = validator.certs().set();
    let Ok(config) = SafetyConfig::new(*genesis.context(), set, me) else {
        return Ok(None);
    };
    let recovered = SafetyRules::recover(config, validator.certs(), &journal.recover()?)
        .map_err(|e| NodeError::Recovery(format!("safety journal: {e}")))?;
    let state = ConsensusState::for_epoch(
        recovered,
        validator.certs().root_certificate(),
        root,
        *genesis.timing(),
        TreeLimits::for_protocol(genesis.limits()),
    )
    .map_err(|e| NodeError::Recovery(e.to_string()))?;
    Ok(Some((Engine::new(validator, EpochLeaders::of(set)), state)))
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

/// The authenticated transport for node `me` (D-75, D-77, D-170).
async fn start_transport(
    spec: &NodeSpec,
    genesis: &ValidatedGenesis,
    me: ValidatorId,
) -> Result<(Transport, mpsc::Receiver<Inbound>), NodeError> {
    let local = Local {
        context: *genesis.context(),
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
    // D-153: any key runs a node; its ID is derived as validator IDs are,
    // and the epoch's set decides whether it validates or follows.
    let me = Blake3IdScheme.validator_id(&spec.signer.public_key());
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
    let follower = boot.consensus.is_none();
    let tree_root = boot.executor.exchange().map(|e| e.tree().root());
    let mut rt = Runtime {
        consensus: boot.consensus,
        follow: Follow::default(),
        links: LinkFetch::default(),
        serve: ServeLimits::default(),
        set_changes: crate::set_change::Pool::default(),
        detector: crate::evidence::Detector::default(),
        evidence: crate::evidence::Pool::default(),
        evidence_gossip_at: None,
        claims_halted: false,
        next_epoch: VecDeque::new(),
        genesis,
        signer: &spec.signer,
        journal: boot.journal,
        store: boot.store,
        executor: boot.executor,
        transport,
        fetches: Fetches::default(),
        timers: BTreeMap::new(),
        pending: if follower {
            VecDeque::new()
        } else {
            VecDeque::from([Input::Start])
        },
        empty,
        mempool,
        signatures,
        pre,
        outgoing: Vec::new(),
        outgoing_entries: Vec::new(),
        last_time: 0,
        gossip_at: None,
        set_change_gossip_at: None,
        committed: boot.index,
        samples: crate::samples::Samples::default(),
        checkpoint_every: spec.checkpoint_every,
        me,
        certifier: StateCertifier::new(),
        versions: boot.versions,
        status: Status {
            replayed: boot.replayed,
            checkpoint: boot.checkpoint.get(),
            state_root: boot.last_result.map(|r| r.state_root),
            tree_root,
            synced_from: synced.map_or(0, Height::get),
            epoch,
            follower,
            ..Status::default()
        },
        _dir: boot.dir,
    };
    rt.adopt_stored_certificate();
    rt.reload_evidence()?;
    rt.audience();
    rt.look_for_missing_link(Duration::ZERO);
    if follower {
        rt.status.started = true;
        rt.follow.poll_at = Some(Instant::now());
        tracing::info!(epoch, "not in the epoch's set: following (D-153)");
    }
    tracing::info!(
        validator = %me,
        listen = %local_addr,
        api = %api.as_ref().map_or_else(|| "off".to_owned(), |(a, _)| a.to_string()),
        finalized = rt.store.finalized_tip().map_or(0, |(h, _)| h.get()),
        replayed = rt.status.replayed,
        checkpoint = rt.status.checkpoint,
        last_voted = rt.consensus.as_ref().map_or(0, |c| c.state.safety().durable().last_voted_view().get()),
        locked = rt.consensus.as_ref().map_or(0, |c| c.state.safety().durable().locked_qc().view().get()),
        "recovered and started"
    );
    if ready
        .send((me, local_addr, api.as_ref().map(|(a, _)| *a)))
        .is_err()
    {
        return Ok(());
    }
    let result = rt.serve(&mut inbox, &mut api_rx, &mut stop, &status).await;
    if result.is_err() {
        // The last status says why the node stopped (`halted` on a root
        // that differs from its certificate, D-127), not the one before.
        rt.publish(&status);
    }
    if let Some((_, task)) = api {
        task.abort();
    }
    rt.transport.shutdown().await;
    result
}

struct Runtime<'a> {
    /// This epoch's consensus, or `None` while following (D-153, D-165).
    consensus: Option<Consensus>,
    follow: Follow,
    links: LinkFetch,
    serve: ServeLimits,
    /// D-173: set-change entries admitted from operators or gossip, to
    /// propose while their epoch is the executed one and none is pending.
    set_changes: crate::set_change::Pool,
    /// D-221: first statements per slot, and the evidence held.
    detector: crate::evidence::Detector,
    evidence: crate::evidence::Pool,
    /// D-221: when this node next re-sends the evidence it holds.
    evidence_gossip_at: Option<Instant>,
    /// D-221: set once this node refused to sign a state claim that
    /// conflicts with one it signed; it signs no more.
    claims_halted: bool,
    /// Messages for the next epoch, until this node starts it.
    next_epoch: VecDeque<Inbound>,
    genesis: &'a ValidatedGenesis,
    signer: &'a Ed25519Signer,
    journal: Journal<SafetyRecord>,
    store: BlockDb<Blake3Hasher, Ed25519Verifier>,
    executor: Exec,
    transport: Transport,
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
    /// D-214: wallet actions and agent transactions from clients, for the
    /// next `Entries` gossip.
    outgoing_entries: Vec<Vec<u8>>,
    /// The latest executed block's time (D-212: agents expire by it).
    last_time: u64,
    gossip_at: Option<Instant>,
    /// D-176: when this node next re-sends its own set-change entries.
    set_change_gossip_at: Option<Instant>,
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
    /// D-205: the state tree at certified heights, for proofs.
    versions: crate::proofs::Versions,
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
            // A follower has no reducer: nothing is queued for it.
            let Some(consensus) = self.consensus.as_mut() else {
                continue;
            };
            let proposed = match &input {
                Input::Message {
                    msg: ConsensusMsg::Proposal(p),
                    ..
                } => Some(p.block.header.id(&Blake3Hasher, self.genesis.context()))
                    .filter(|id| consensus.state.tree().get(id).is_none()),
                _ => None,
            };
            let effects = consensus.engine.step(&mut consensus.state, input);
            for effect in effects {
                self.apply(effect)?;
            }
            let tree = self.consensus.as_ref().map(|c| c.state.tree());
            if let Some(block) = proposed.and_then(|id| tree?.get(&id)) {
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
        let s = &mut self.status;
        // Found once per view: recomputed only until the view's block is
        // held, and when the view changes (`s.view` is still the last one).
        match &self.consensus {
            None => s.next_leader = None,
            Some(c) if s.next_leader.is_none() || s.view != c.state.current_view() => {
                s.next_leader = next_on_track(c);
            }
            Some(_) => {}
        }
        match &self.consensus {
            Some(c) => {
                let committed = c.state.committed();
                let safety = c.state.safety().durable();
                s.committed = committed.height;
                s.committed_id = Some(committed.id);
                s.last_voted = safety.last_voted_view();
                s.locked_view = safety.locked_qc().view();
            }
            None => {
                if let Ok((height, id)) = self.store.finalized_tip() {
                    s.committed = height;
                    s.committed_id = Some(id);
                }
            }
        }
        s.follower = self.consensus.is_none();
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
        s.evidence_held = self.evidence.count(sagittarius_types::ENTRY_EVIDENCE);
        s.registrations_held = self.evidence.count(sagittarius_types::ENTRY_REGISTRATION);
        let connected = self.transport.connected();
        let dropped = connected
            .iter()
            .filter_map(|p| self.transport.stats(p))
            .map(|stats| stats.dropped)
            .sum();
        if connected.len() != s.peers_connected {
            tracing::info!(peers = connected.len(), "peers connected");
        }
        s.peers_connected = connected.len();
        s.queue_dropped = dropped;
        if let Some(c) = &self.consensus {
            let view = c.state.current_view();
            self.samples.in_view(view);
            if view != s.view {
                tracing::debug!(
                    view = view.get(),
                    leader = %c.engine.leaders().leader(view),
                    "entered view"
                );
            }
            s.view = view;
        }
        status.send_replace(s.clone());
    }

    fn next_wake(&self) -> Option<Instant> {
        [
            self.timers.values().min().copied(),
            self.fetches.next_deadline(),
            self.gossip_at,
            self.follow.poll_at,
            self.links.at,
            self.set_change_gossip_at,
            self.evidence_gossip_at,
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
            if self.follow.fetch == Some(fetch) {
                self.follow.fetch = None;
                self.follow.poll_at = Some(now);
            } else if self.links.fetch == Some(fetch) {
                // Asked again at once, of another peer (the next ID).
                self.links.fetch = None;
                self.links.at = Some(now);
            } else {
                self.pending.push_back(Input::FetchFailed(fetch));
            }
        }
        if self.follow.poll_at.is_some_and(|at| at <= now) {
            self.follow.poll_at = None;
            self.poll();
        }
        if self.links.at.is_some_and(|at| at <= now) {
            self.links.at = None;
            self.fetch_link();
        }
        if self.gossip_at.is_some_and(|at| at <= now) {
            self.gossip_at = None;
            self.gossip();
        }
        if self.set_change_gossip_at.is_some_and(|at| at <= now) {
            self.gossip_set_changes(now);
        }
        if self.evidence_gossip_at.is_some_and(|at| at <= now) {
            self.gossip_evidence(now);
        }
    }

    /// D-87: sends transactions admitted from clients to every validator,
    /// in batches within the payload limits; D-214: wallet actions and agent
    /// transactions likewise, in `Entries` messages.
    fn gossip(&mut self) {
        let txs = std::mem::take(&mut self.outgoing);
        self.gossip_batches(txs, ConsensusMsg::Transactions);
        let entries = std::mem::take(&mut self.outgoing_entries);
        self.gossip_batches(entries, ConsensusMsg::Entries);
    }

    fn gossip_batches(&mut self, items: Vec<Vec<u8>>, message: fn(Payload) -> ConsensusMsg) {
        let limits = self.genesis.limits();
        let mut batch: Vec<Vec<u8>> = Vec::new();
        let mut bytes = 0u64;
        for tx in items {
            let full = batch.len() as u64 >= u64::from(limits.max_block_txs)
                || bytes + tx.len() as u64 > u64::from(limits.max_payload_bytes);
            if full && !batch.is_empty() {
                let send = std::mem::take(&mut batch);
                let _ = self.transport.broadcast(&message(Payload::new(send)));
                bytes = 0;
            }
            bytes += tx.len() as u64;
            batch.push(tx);
        }
        if !batch.is_empty() {
            let _ = self.transport.broadcast(&message(Payload::new(batch)));
        }
    }

    /// Admits a wallet action or agent transaction (D-214), kind byte
    /// first; one from a client is queued for `Entries` gossip.
    fn admit_entry(&mut self, entry: &[u8], from_client: bool) -> Submitted {
        if matches!(
            entry.first(),
            Some(&(sagittarius_types::ENTRY_EVIDENCE | sagittarius_types::ENTRY_REGISTRATION))
        ) && self.genesis.context().is_v5()
        {
            return self.admit_pooled(entry, from_client);
        }
        let rules = crate::entries::ExchangeRules {
            executor: &self.executor,
            context: *self.genesis.context(),
            limits: *self.genesis.limits(),
            verifier: &self.signatures,
            now: self.last_time,
        };
        let admitted = self.mempool.admit_entry(entry, &rules);
        self.admitted(admitted, entry, from_client, true)
    }

    /// Admits a transaction; one from a client is queued for gossip.
    fn admit(&mut self, bytes: &[u8], from_client: bool) -> Submitted {
        let executor = &self.executor;
        let nonces = |a: &sagittarius_types::AccountId| executor.nonce(a);
        let admitted = self.mempool.admit(bytes, &nonces);
        self.admitted(admitted, bytes, from_client, false)
    }

    fn admitted(
        &mut self,
        admitted: Result<sagittarius_mempool::Admitted, sagittarius_mempool::Rejection>,
        bytes: &[u8],
        from_client: bool,
        tagged: bool,
    ) -> Submitted {
        match admitted {
            Ok(a) => {
                if a.fresh {
                    if from_client {
                        self.status.txs_submitted += 1;
                        self.samples.admitted(a.id);
                        if tagged {
                            self.outgoing_entries.push(bytes.to_vec());
                        } else {
                            self.outgoing.push(bytes.to_vec());
                        }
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

    /// D-173: admits a set-change entry (`0x01 ‖ SetChange`) if executing
    /// it now would make it pending, holding at most a few, as this node's
    /// own if its operator submitted it. The checks are execution's
    /// (D-162): epoch, nothing pending, a valid set, quorum power of the
    /// current set, every signature. A held entry is known before any
    /// check, and one whose set is already pending is reported as such
    /// (D-176).
    fn admit_set_change(&mut self, entry: &[u8], own: bool) -> Result<Admission, String> {
        let context = self.genesis.context();
        let body = sagittarius_execution::set_change_body(entry, context)
            .ok_or("not a set-change entry of a version 2 chain")?;
        if self.set_changes.contains(entry) {
            self.set_changes.insert(entry, own);
            return Ok(Admission::Known);
        }
        let system = self.executor.system().ok_or("this chain has no epochs")?;
        // D-219: on version 5 a set naming a caught key is refused.
        let exchange = self.executor.exchange();
        let v5 = context.is_v5();
        let removed =
            |id: &sagittarius_types::ValidatorId| v5 && exchange.is_some_and(|e| e.is_caught(id));
        let refused = match system.check_set_change_removing(
            body,
            context,
            &Blake3Hasher,
            &self.signatures,
            &removed,
        ) {
            Err(_) => Some("malformed".to_string()),
            Ok(Some(SetChangeOutcome::AlreadyPending))
                if decode_exact::<SetChange>(body, DecodeLimits::new(0, 0)).is_ok_and(|c| {
                    c.next_epoch == system.epoch().checked_next().unwrap_or(c.next_epoch)
                        && system.pending() == Some(c.validators.as_slice())
                }) =>
            {
                return Ok(Admission::Pending);
            }
            Ok(Some(outcome)) => Some(outcome.name().to_string()),
            Ok(None) => None,
        };
        if let Some(reason) = refused {
            self.status.set_changes_refused += 1;
            return Err(reason);
        }
        self.set_changes.insert(entry, own);
        self.status.set_changes_admitted += 1;
        tracing::info!(
            next_epoch = crate::set_change::entry_next_epoch(entry).unwrap_or(0),
            "set change admitted"
        );
        Ok(Admission::Accepted)
    }

    /// D-173: a gossiped set change is admitted by the same checks as an
    /// operator's, and never forwarded again.
    fn on_set_change(&mut self, change: &sagittarius_types::SetChange) {
        let mut entry = vec![sagittarius_types::ENTRY_SET_CHANGE];
        change.encode(&mut entry);
        let _ = self.admit_set_change(&entry, false);
    }

    /// D-176: sends this node's own held entries to the current set, now
    /// and every [`SET_CHANGE_REGOSSIP`] while it holds any and no set is
    /// pending.
    fn gossip_set_changes(&mut self, now: Instant) {
        self.set_change_gossip_at = None;
        if self.executor.system().is_none_or(|s| s.pending().is_some()) {
            return;
        }
        let own: Vec<Vec<u8>> = self.set_changes.own().map(<[u8]>::to_vec).collect();
        for entry in &own {
            if let Some(Ok(change)) = entry
                .get(1..)
                .map(|b| decode_exact::<SetChange>(b, DecodeLimits::new(0, 0)))
            {
                let _ = self.transport.broadcast(&ConsensusMsg::SetChange(change));
            }
        }
        if !own.is_empty() {
            self.set_change_gossip_at = Some(now + SET_CHANGE_REGOSSIP);
        }
    }

    /// D-218, D-221: remembers a member's signed proposal, vote or state
    /// claim, sent by that member itself, in the current or previous
    /// epoch; a second, different one for the same slot, when both verify,
    /// is evidence, admitted as this node's own.
    fn detect(&mut self, from: &ValidatorId, msg: &ConsensusMsg) {
        use crate::evidence::CAP;
        use sagittarius_types::{Evidence, ValidatorEntry, Verifier};
        let context = *self.genesis.context();
        if !context.is_v5() {
            return;
        }
        let Some(signed) = signed_statement(msg, &context) else {
            return;
        };
        if signed.signer != *from
            || self
                .evidence
                .contains(&(sagittarius_types::ENTRY_EVIDENCE, signed.signer))
        {
            return;
        }
        if self
            .executor
            .exchange()
            .is_some_and(|e| e.is_caught(&signed.signer))
        {
            return;
        }
        let Some(validator) = self.store.validator_of(signed.epoch) else {
            return;
        };
        let set = validator.certs().set();
        let Some(key) = set
            .index_of(&signed.signer)
            .and_then(|i| set.get(i))
            .map(|v| *v.public_key())
        else {
            return;
        };
        // Two epochs' members share the memory.
        let share = CAP / (2 * set.len()).max(1);
        let Some(earlier) = self.detector.observe(&signed, share) else {
            return;
        };
        let entries: Vec<ValidatorEntry> = set
            .validators()
            .iter()
            .map(|v| ValidatorEntry {
                id: v.id(),
                public_key: *v.public_key(),
                voting_power: v.voting_power(),
            })
            .collect();
        let Some(evidence) = Evidence::new(
            key,
            signed.epoch,
            entries,
            signed.slot,
            earlier,
            (signed.what, signed.signature),
        ) else {
            return;
        };
        let statements = evidence.statements(context);
        let verifies = |i: usize| {
            let (domain, bytes, signature) = &statements[i];
            self.signatures
                .verify(&key, *domain, bytes, signature)
                .is_ok()
        };
        let new = usize::from(statements[0].2 != signed.signature);
        if !verifies(new) {
            return;
        }
        if !verifies(1 - new) {
            // The remembered one was forged: remember the genuine one.
            self.detector.replace(&signed);
            return;
        }
        self.status.evidence_detected += 1;
        tracing::warn!(
            offender = %signed.signer,
            epoch = signed.epoch.get(),
            slot = ?signed.slot,
            "caught a validator signing two conflicting statements (D-218)"
        );
        let _ = self.admit_pooled(&evidence.entry(), true);
    }

    /// D-221, D-222: admits evidence or a registration that executing now
    /// would take effect with, one per kind and validator, persisting it
    /// before holding it; `own` (detected here, or from a client) is
    /// re-sent until committed. Gossiped entries are never forwarded again.
    fn admit_pooled(&mut self, entry: &[u8], own: bool) -> Submitted {
        let refuse = |reason: String, retry: bool| Submitted::Rejected { reason, retry };
        let kind = entry.first().copied().unwrap_or_default();
        let what = if kind == sagittarius_types::ENTRY_EVIDENCE {
            "evidence"
        } else {
            "registration"
        };
        let (subject, id) = match check_pooled(&self.executor, self.genesis, entry, self.last_time)
        {
            Some(Ok(checked)) => checked,
            Some(Err(reason)) => {
                if kind == sagittarius_types::ENTRY_EVIDENCE {
                    self.status.evidence_refused += 1;
                } else {
                    self.status.registrations_refused += 1;
                }
                return refuse(format!("{what} refused: {reason}"), false);
            }
            None => return refuse("this chain has no exchange".into(), false),
        };
        if self.evidence.contains(&subject) {
            return Submitted::Admitted { id, fresh: false };
        }
        if self.evidence.len() >= crate::evidence::Pool::MAX {
            return refuse("the evidence pool is full".into(), true);
        }
        // D-218: persisted before it is acted on.
        if let Err(e) = self.store.put_evidence(id.as_bytes(), entry) {
            tracing::error!(error = %e, "could not persist {what}");
            return refuse(format!("could not persist the {what}"), true);
        }
        self.evidence.insert(subject, entry.to_vec(), id, own);
        if kind == sagittarius_types::ENTRY_EVIDENCE {
            self.status.evidence_admitted += 1;
            tracing::warn!(offender = %subject.1, own, "evidence admitted (D-221)");
        } else {
            self.status.registrations_admitted += 1;
            tracing::info!(validator = %subject.1, own, "registration admitted (D-222)");
        }
        if own && self.evidence_gossip_at.is_none() {
            self.evidence_gossip_at = Some(Instant::now());
        }
        Submitted::Admitted { id, fresh: true }
    }

    /// D-221: sends this node's own evidence and registrations to every
    /// validator, now and every [`EVIDENCE_REGOSSIP`] while it holds any.
    fn gossip_evidence(&mut self, now: Instant) {
        self.evidence_gossip_at = None;
        let own: Vec<Vec<u8>> = self.evidence.own().map(<[u8]>::to_vec).collect();
        if own.is_empty() {
            return;
        }
        self.gossip_batches(own, ConsensusMsg::Entries);
        self.evidence_gossip_at = Some(now + EVIDENCE_REGOSSIP);
    }

    /// D-221, D-222: forgets pooled entries that executing now would not
    /// take effect with: committed (the offender caught, the key
    /// registered), or evidence too old.
    fn prune_evidence(&mut self) -> Result<(), NodeError> {
        if self.evidence.is_empty() {
            return Ok(());
        }
        let executor = &self.executor;
        let genesis = self.genesis;
        let now = self.last_time;
        let gone = self
            .evidence
            .retain(|_, entry| matches!(check_pooled(executor, genesis, entry, now), Some(Ok(_))));
        for ((kind, validator), id) in gone {
            self.store.delete_evidence(id.as_bytes())?;
            tracing::info!(kind, validator = %validator, "pooled entry done (D-221, D-222)");
        }
        Ok(())
    }

    /// D-221: what was pooled before a restart, held again as this node's
    /// own until committed.
    fn reload_evidence(&mut self) -> Result<(), NodeError> {
        for (_, entry) in self.store.evidence()? {
            if let Some(Ok((subject, id))) =
                check_pooled(&self.executor, self.genesis, &entry, self.last_time)
            {
                self.evidence.insert(subject, entry, id, true);
            }
        }
        if !self.evidence.is_empty() {
            tracing::info!(
                held = self.evidence.len(),
                "pooled entries reloaded (D-221)"
            );
            self.evidence_gossip_at = Some(Instant::now());
        }
        self.prune_evidence()
    }

    /// D-221: the state-claim journal. Before signing `claim` in `epoch`,
    /// records it durably; refuses (and signs no more claims) if a
    /// different claim was signed for the same slot. Version 5 only, where
    /// a second claim is slashable.
    fn guard_claim(&mut self, epoch: EpochNumber, claim: &StateClaim) -> Result<bool, NodeError> {
        if !self.genesis.context().is_v5() {
            return Ok(true);
        }
        let mut slot = [0u8; 17];
        slot[..8].copy_from_slice(&epoch.get().to_be_bytes());
        slot[8..16].copy_from_slice(&claim.height.get().to_be_bytes());
        slot[16] = claim.commitment;
        let bytes = claim.to_canonical_bytes();
        match self.store.signed_claim(&slot)? {
            Some(signed) if signed == bytes => Ok(true),
            Some(_) => {
                self.claims_halted = true;
                self.status.claims_refused += 1;
                tracing::error!(
                    epoch = epoch.get(),
                    height = claim.height.get(),
                    commitment = claim.commitment,
                    "refused to sign a state claim conflicting with one signed before: \
                     this node's execution differs from its own past; it signs no more \
                     state claims (D-221)"
                );
                Ok(false)
            }
            None => {
                // Kept back to the oldest epoch evidence is still accepted
                // for.
                let keep_from = self
                    .executor
                    .exchange()
                    .and_then(sagittarius_orderbook::Exchange::oldest_epoch)
                    .map_or(epoch.get(), |e| e.get().min(epoch.get()));
                self.store.put_signed_claim(&slot, &bytes, keep_from)?;
                Ok(true)
            }
        }
    }

    /// D-173: the executed epoch, its set in set order, and the pending set.
    fn validators_json(&self) -> Option<serde_json::Value> {
        let system = self.executor.system()?;
        let entries = |v: &[sagittarius_types::ValidatorEntry]| -> Vec<serde_json::Value> {
            v.iter()
                .map(|e| {
                    serde_json::json!({
                        "id": crate::api::hex(e.id.as_bytes()),
                        "public_key": crate::api::hex(e.public_key.as_bytes()),
                        "power": e.voting_power.get(),
                    })
                })
                .collect()
        };
        Some(serde_json::json!({
            "epoch": system.epoch().get(),
            "height": self.executor.applied_height().get(),
            "validators": entries(system.current()),
            "pending": system.pending().map(entries),
        }))
    }

    fn request(&mut self, request: ApiRequest) {
        match request {
            ApiRequest::Submit { bytes, reply } => {
                let _ = reply.send(self.admit(&bytes, true));
            }
            ApiRequest::SubmitEntry { entry, reply } => {
                let _ = reply.send(self.admit_entry(&entry, true));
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
            ApiRequest::Proof { query, reply } => {
                let tree = self.versions.newest().map(|(height, tree)| {
                    (height, tree, self.store.tree_cert(height).ok().flatten())
                });
                let store = &self.store;
                let link = |epoch| store.epoch_link(epoch).ok().flatten();
                let view = crate::proofs::View {
                    hasher: &Blake3Hasher,
                    config: self
                        .executor
                        .exchange()
                        .map(sagittarius_orderbook::Exchange::config),
                    certifies_tree: self.genesis.context().is_v3(),
                    has_epochs: self.genesis.context().is_v2(),
                    tree,
                    wire: self.genesis.wire(),
                    epoch: self.store.epoch(),
                    link: &link,
                };
                let _ = reply.send(crate::proofs::answer(&view, &query));
            }
            ApiRequest::Read { read, reply } => {
                let view = crate::reads::View {
                    exchange: self.executor.exchange(),
                    trades: &self.committed.trades,
                    height: self.executor.applied_height().get(),
                    state_root: self.executor.last_result().map(|r| r.state_root),
                    certified: self.status.certified,
                    sets: self.executor.system().map(|s| (s.current(), s.pending())),
                    time: self.last_time,
                };
                let _ = reply.send(crate::reads::answer(&view, &read));
            }
            ApiRequest::SetChange { entry, reply } => {
                let result = self.admit_set_change(&entry, true);
                if result == Ok(Admission::Accepted) {
                    self.gossip_set_changes(Instant::now());
                }
                let _ = reply.send(result.map(|admission| {
                    (
                        admission,
                        crate::set_change::entry_next_epoch(&entry).unwrap_or(0),
                    )
                }));
            }
            ApiRequest::Validators { reply } => {
                let _ = reply.send(self.validators_json());
            }
            ApiRequest::Certificate {
                height,
                commitment,
                reply,
            } => {
                let height = Height::new(height);
                let stored = if commitment == COMMITMENT_TREE {
                    self.store.tree_cert(height)
                } else {
                    self.store.state_cert(height)
                };
                let _ = reply.send(stored.ok().flatten());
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
                        None if self.evidence.holds(&id) => Lookup::Pending { in_flight: false },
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
        let (lanes, ended, ids) = self.committed.add(block, result, self.genesis);
        for id in &ids {
            self.samples.executed(id);
        }
        self.status.txs_committed += block.payload().transactions().len() as u64;
        if let Some(time) = block.timestamp() {
            self.last_time = self.last_time.max(time.get());
        }
        let executor = &self.executor;
        let now = self.last_time;
        self.mempool.committed_lanes(
            lanes
                .into_iter()
                .map(|lane| (lane, crate::entries::lane_nonce(executor, lane, now)))
                .chain(ended.into_iter().map(|lane| (lane, u64::MAX))),
        );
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

    /// Marks a proposal's entries in flight in the mempool.
    fn observe_proposal(&mut self, p: &sagittarius_types::Proposal) {
        let rules = crate::entries::ExchangeRules {
            executor: &self.executor,
            context: *self.genesis.context(),
            limits: *self.genesis.limits(),
            verifier: &self.signatures,
            now: self.last_time,
        };
        self.mempool.observe_proposal_with(
            p.block.payload.transactions.iter().map(Vec::as_slice),
            p.block.header.round,
            &rules,
        );
    }

    /// D-87: gossiped transactions are admitted by the same rules as a
    /// client's, never forwarded again; D-214: so too wallet actions and
    /// agent transactions.
    fn on_gossip(&mut self, msg: &ConsensusMsg) {
        match msg {
            ConsensusMsg::Transactions(payload) => {
                for tx in &payload.transactions {
                    self.admit(tx, false);
                }
            }
            ConsensusMsg::Entries(payload) => {
                for entry in &payload.transactions {
                    self.admit_entry(entry, false);
                }
            }
            _ => {}
        }
    }

    /// D-84: a sync answer reaches the reducer only from the peer asked.
    /// State votes and checkpoint requests are handled here (D-127, D-130).
    /// Any node may connect (D-170): consensus messages count only from the
    /// set of the epoch they name, and sync answers are budgeted per peer.
    fn receive(&mut self, inbound: Inbound) -> Result<(), NodeError> {
        // D-151 B3: consensus messages count only in their own epoch; the
        // next epoch's wait until this node starts it.
        if let Some(epoch) = inbound.msg.epoch() {
            let current = self.store.epoch();
            if !self.may_speak(epoch, &inbound.from) {
                return Ok(());
            }
            if epoch <= current && epoch.get() + 1 >= current.get() {
                self.detect(&inbound.from, &inbound.msg);
            }
            if epoch < current {
                // D-169: a validator still in an epoch that closed here,
                // perhaps one outside the next set, which hears nothing of
                // it: tell it, with a message of this epoch, so it syncs up
                // to the boundary. Budgeted like a sync answer.
                if self.serve.allow(inbound.from, false, Instant::now()) {
                    let hint = ConsensusMsg::NewView(sagittarius_types::NewView {
                        view: Round::new(1),
                        high_qc: sagittarius_types::ParentCertificate::EpochStart(current),
                    });
                    let _ = self.transport.send(&inbound.from, &hint);
                }
                return Ok(());
            }
            if epoch > current {
                // A later epoch's message also tells the current reducer
                // that its epoch closed: it syncs up to its boundary.
                if self.consensus.is_some() {
                    self.pending.push_back(Input::Message {
                        from: inbound.from,
                        msg: inbound.msg.clone(),
                        now: wall_clock(),
                    });
                }
                if epoch.get() == current.get() + 1 && self.next_epoch.len() < NEXT_EPOCH_BUFFER {
                    self.next_epoch.push_back(inbound);
                }
                return Ok(());
            }
            if self.consensus.is_none() {
                return Ok(());
            }
        }
        let from = inbound.from;
        let msg = inbound.msg;
        match &msg {
            ConsensusMsg::Transactions(_) | ConsensusMsg::Entries(_) => {
                self.on_gossip(&msg);
                return Ok(());
            }
            ConsensusMsg::StateVote(vote) => return self.on_state_vote(vote),
            ConsensusMsg::SetChange(change) => {
                self.on_set_change(change);
                return Ok(());
            }
            ConsensusMsg::SnapshotRequest(request) => {
                if !self.serve.allow(from, true, Instant::now()) {
                    self.status.serve_refused += 1;
                    return Ok(());
                }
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
            ConsensusMsg::SyncRequest(request) => {
                if !self.serve.allow(from, false, Instant::now()) {
                    self.status.serve_refused += 1;
                    return Ok(());
                }
                // A follower answers committed ranges from its store; a
                // validator's reducer answers both kinds.
                if self.consensus.is_none() {
                    if let SyncKind::Committed { .. } = request.kind {
                        self.serve_committed(from, request);
                    }
                    return Ok(());
                }
            }
            ConsensusMsg::SyncResponse(r) => {
                if !self.fetches.answer(FetchId::new(r.request_id.get()), from) {
                    return Ok(());
                }
                let fetch = Some(FetchId::new(r.request_id.get()));
                if self.follow.fetch == fetch || self.links.fetch == fetch {
                    let ConsensusMsg::SyncResponse(r) = msg else {
                        return Ok(());
                    };
                    return self.on_own_fetch(from, &r);
                }
            }
            ConsensusMsg::Proposal(p) => self.observe_proposal(p),
            _ => {}
        }
        if self.consensus.is_none() {
            return Ok(());
        }
        self.pending.push_back(Input::Message {
            from,
            msg,
            now: wall_clock(),
        });
        Ok(())
    }

    /// D-170: whether `from` is in the set of `epoch`, as far as this node
    /// knows it: the current epoch's from the store, the next one's from
    /// execution (the pending set, or the same validators).
    fn may_speak(&self, epoch: EpochNumber, from: &ValidatorId) -> bool {
        if let Some(validator) = self.store.validator_of(epoch) {
            return validator.certs().set().index_of(from).is_some();
        }
        if epoch.get() != self.store.epoch().get() + 1 {
            return true; // further ahead: dropped later, never buffered
        }
        self.executor
            .system()
            .is_none_or(|system| system.next_validators().iter().any(|v| v.id == *from))
    }

    /// Answers a committed-range request from the store (D-66).
    fn serve_committed(&mut self, to: ValidatorId, request: &SyncRequest) {
        let mut response = serve_committed(&self.store, request, self.genesis.limits());
        if !response.blocks.is_empty() {
            self.status.ranges_served += 1;
        }
        self.attach_certificates(&mut response);
        let _ = self
            .transport
            .send(&to, &ConsensusMsg::SyncResponse(response));
    }

    /// D-153: asks a connected peer for the committed range above the
    /// finalized tip; the answer comes to [`Self::on_followed`].
    fn poll(&mut self) {
        if self.consensus.is_some() || self.follow.fetch.is_some() {
            return;
        }
        let Ok((tip, _)) = self.store.finalized_tip() else {
            return;
        };
        let Some(from_height) = tip.checked_next() else {
            return;
        };
        self.follow.next += 1;
        let fetch = FetchId::new(FOLLOW_FETCH | self.follow.next);
        self.follow.fetch = Some(fetch);
        self.status.range_fetches += 1;
        self.fetch(
            fetch,
            SyncKind::Committed {
                from_height,
                max: self.genesis.limits().max_sync_blocks,
            },
        );
    }

    /// D-153: a follower's committed range: checked against the finalized
    /// tip under the epoch's set, made final in the store, executed, and the
    /// next epoch begun at its boundary. Then the next poll: at once after
    /// progress, else after 4Δ.
    fn on_followed(&mut self, from: ValidatorId, response: &SyncResponse) -> Result<(), NodeError> {
        self.follow.fetch = None;
        let (height, id) = self.store.finalized_tip()?;
        let tip = ParentRef {
            id,
            height,
            round: Round::ZERO,
            timestamp: Millis::ZERO,
        };
        let checked =
            sagittarius_consensus::verify_committed(self.store.validator(), &tip, response);
        let committed = match checked {
            Ok(committed) => committed,
            Err(e) => {
                if !response.blocks.is_empty() {
                    tracing::warn!(from = %from, reason = %e, "committed range refused");
                }
                self.follow.poll_at = Some(Instant::now() + 4 * self.delta());
                return Ok(());
            }
        };
        for block in &committed.blocks {
            self.store.insert_validated(block.clone())?;
        }
        if committed.proof.bridge.is_empty() {
            self.store.index_qc(committed.proof.tip_qc.clone())?;
        }
        self.follow.commits += 1;
        let ids: Vec<BlockId> = committed.blocks.iter().map(ValidatedBlock::id).collect();
        self.store.finalize(
            CommitId::new(self.follow.commits),
            &ids,
            committed.proof.clone(),
        )?;
        self.status.commits += 1;
        self.execute_finalized(&committed.blocks)?;
        self.take_certificates(&response.certificates)?;
        let last = committed
            .blocks
            .last()
            .map_or(tip, ValidatedBlock::as_parent);
        tracing::debug!(height = last.height.get(), from = %from, "followed");
        self.follow.poll_at = Some(Instant::now());
        if self.store.validator().boundary() == Some(last.height) {
            self.begin_next_epoch(last)?;
        }
        Ok(())
    }

    /// D-206: finds the lowest closed epoch whose link is missing while its
    /// boundary block is finalized here, and asks for it after `delay`
    /// unless a fetch is in flight. A node restored from a checkpoint holds
    /// no blocks below it, nor needs to: those links came with the offer.
    fn look_for_missing_link(&mut self, delay: Duration) {
        let was = self.links.missing.take();
        let wire = self.genesis.wire();
        let Some(length) = wire.epoch_length.filter(|l| wire.is_v2() && *l > 0) else {
            return;
        };
        for epoch in 0..self.store.epoch().get() {
            let epoch = EpochNumber::new(epoch);
            if !matches!(self.store.epoch_link(epoch), Ok(None)) {
                continue;
            }
            let boundary = Height::new(epoch.get().saturating_add(1).saturating_mul(length));
            if !matches!(self.store.finalized_at(boundary), Ok(Some(_))) {
                continue;
            }
            if was != Some(epoch) {
                self.links.tries = 0;
            }
            self.links.missing = Some(epoch);
            if self.links.fetch.is_none() {
                self.links.at = Some(Instant::now() + delay);
            }
            return;
        }
    }

    /// D-206: asks a peer for the committed range at the missing link's
    /// boundary, unless the link arrived meanwhile.
    fn fetch_link(&mut self) {
        let Some(epoch) = self.links.missing else {
            return;
        };
        if self.links.fetch.is_some() {
            return;
        }
        if !matches!(self.store.epoch_link(epoch), Ok(None)) {
            self.look_for_missing_link(Duration::ZERO);
            return;
        }
        let Some(length) = self.genesis.wire().epoch_length else {
            return;
        };
        self.links.next += 1;
        let fetch = FetchId::new(LINK_FETCH | self.links.next);
        self.links.fetch = Some(fetch);
        self.status.link_fetches += 1;
        self.fetch(
            fetch,
            SyncKind::Committed {
                from_height: Height::new(epoch.get().saturating_add(1).saturating_mul(length)),
                // The boundary block and the child that proves it: the
                // least a committed range answers.
                max: 2,
            },
        );
    }

    /// An answer to this node's own fetch, not the reducer's: a follower's
    /// range (D-153) or a missing link's (D-206).
    fn on_own_fetch(
        &mut self,
        from: ValidatorId,
        response: &SyncResponse,
    ) -> Result<(), NodeError> {
        if self.follow.fetch == Some(FetchId::new(response.request_id.get())) {
            self.on_followed(from, response)
        } else {
            self.on_link_fetched(response)
        }
    }

    /// D-206: the certificates the boundary's range carried, taken as a
    /// follower takes them (D-177); asked again if still missing, after 8Δ
    /// doubling to 256Δ, so a link no peer serves costs little.
    fn on_link_fetched(&mut self, response: &SyncResponse) -> Result<(), NodeError> {
        self.links.fetch = None;
        self.take_certificates(&response.certificates)?;
        self.links.tries = self.links.tries.saturating_add(1);
        self.look_for_missing_link(link_backoff(self.delta(), self.links.tries));
        Ok(())
    }

    /// D-177: on version 2, a response with blocks carries the stored state
    /// certificates at certified heights from [`CERT_LOOKBACK`] below its
    /// first block up to its last, in height order and within the response
    /// cap, so a follower also gets certificates that formed after it took
    /// their heights.
    fn attach_certificates(&self, response: &mut SyncResponse) {
        let wire = self.genesis.wire();
        if !wire.is_v2() {
            return;
        }
        let heights = response.blocks.iter().map(|b| b.header.height.get());
        let (Some(low), Some(high)) = (heights.clone().min(), heights.max()) else {
            return;
        };
        let cap = self.genesis.limits().max_sync_response_bytes();
        let mut size = response.to_canonical_bytes().len() as u64 + 4;
        // D-203: on version 3, each height's commitment 2 certificate
        // follows its commitment 1 certificate.
        let tree = self.genesis.context().is_v3();
        let first = low.saturating_sub(CERT_LOOKBACK).max(1);
        for height in (first..=high).filter(|h| is_certified_height(Height::new(*h))) {
            let height = Height::new(height);
            let stored = [
                self.store.served_state_cert(height),
                if tree {
                    self.store.tree_cert(height)
                } else {
                    Ok(None)
                },
            ];
            for found in stored {
                let Ok(Some(bytes)) = found else {
                    continue;
                };
                let Ok(cert) = decode_exact_with::<StateCertificate>(&bytes, &wire) else {
                    continue;
                };
                size += bytes.len() as u64;
                if size > cap {
                    return;
                }
                response.certificates.push(cert);
            }
        }
    }

    /// D-177: the certificates a committed range carried, once its blocks
    /// are executed: each verified under its epoch's set, for a height this
    /// node finalized with the same block, compared with this node's own
    /// root there and stored.
    fn take_certificates(&mut self, certificates: &[StateCertificate]) -> Result<(), NodeError> {
        for cert in certificates {
            let height = cert.claim.height;
            // Executed as soon as final (D-172), so a finalized height is an
            // executed one.
            if self.store.finalized_at(height)? != Some(cert.claim.block_id) {
                continue;
            }
            let Some(validator) = self.store_validator(cert.epoch) else {
                continue;
            };
            let Ok(verified) = validator.certs().verify_state_cert(cert) else {
                self.status.certificates_refused += 1;
                continue;
            };
            let outcome = self.certifier.received(verified);
            self.on_certified(outcome)?;
        }
        Ok(())
    }

    /// D-127: after executing a certified height, sign the state root, send
    /// it to every validator, and count it towards the certificate; on
    /// protocol version 3 the same for the state tree's root under
    /// commitment 2 (D-203).
    fn certify_own(
        &mut self,
        block: &ValidatedBlock,
        result: &ExecutionResult,
    ) -> Result<(), NodeError> {
        if !is_certified_height(block.height()) {
            return Ok(());
        }
        let mut claims = Vec::with_capacity(2);
        for &commitment in commitments(self.genesis.context()) {
            let state_root = if commitment == COMMITMENT_TREE {
                // Version 3 runs the exchange, which keeps the tree.
                let Some(exchange) = self.executor.exchange() else {
                    return Err(NodeError::Execution(
                        "protocol version 3 without the exchange's tree".into(),
                    ));
                };
                exchange.tree().root()
            } else {
                result.state_root
            };
            claims.push(StateClaim {
                height: block.height(),
                block_id: block.id(),
                commitment,
                state_root,
                // D-152: the set execution chose for the next epoch; the
                // same on both claims.
                next_set_hash: self.executor.boundary_set_hash(block.height()),
            });
        }
        // Every node compares its own roots with the certificates (D-177:
        // followers too); a member also signs them.
        for &claim in &claims {
            let outcome = self.certifier.own(claim);
            self.on_certified(outcome)?;
        }
        // D-151 B3: signed by the block's epoch's validators.
        let epoch = block.header().epoch;
        if self
            .store_validator(epoch)
            .is_none_or(|v| v.certs().set().index_of(&self.me).is_none())
        {
            return Ok(());
        }
        if self.claims_halted {
            return Ok(());
        }
        for claim in claims {
            if !self.guard_claim(epoch, &claim)? {
                return Ok(());
            }
            let vote = StateVote::sign(self.signer, *self.genesis.context(), epoch, claim, self.me);
            let _ = self.transport.broadcast(&ConsensusMsg::StateVote(vote));
            self.on_state_vote(&vote)?;
        }
        Ok(())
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
                let bytes = cert.cert().to_canonical_bytes();
                if cert.claim().commitment == COMMITMENT_TREE {
                    self.store.put_tree_cert(height, &bytes)?;
                    self.versions.certified(height);
                    self.status.tree_certified = self.status.tree_certified.max(height.get());
                    self.status.tree_certs += 1;
                } else {
                    self.store.put_state_cert(height, &bytes)?;
                    self.status.certified = self.status.certified.max(height.get());
                    self.status.state_certs += 1;
                }
                tracing::debug!(
                    height = height.get(),
                    commitment = cert.claim().commitment,
                    "state certified"
                );
                Ok(())
            }
            Certified::Diverged { ours, certified } => {
                tracing::error!(
                    height = ours.height.get(),
                    commitment = ours.commitment,
                    ours = %ours.state_root,
                    certified = %certified.state_root,
                    "own state root differs from the certificate: stopping"
                );
                self.status.halted = true;
                Err(NodeError::Execution(format!(
                    "state root at height {} under commitment {} differs from its certificate",
                    ours.height, ours.commitment
                )))
            }
        }
    }

    /// The newest stored certificate, verified, so the status and the
    /// comparison with own roots start from it.
    fn adopt_stored_certificate(&mut self) {
        let stored = [
            (COMMITMENT_LTHASH, self.store.latest_state_cert()),
            (COMMITMENT_TREE, self.store.latest_tree_cert()),
        ];
        for (commitment, found) in stored {
            let Ok(Some((height, bytes))) = found else {
                continue;
            };
            let cert = decode_exact_with::<StateCertificate>(&bytes, &self.genesis.wire())
                .ok()
                .and_then(|c| {
                    let validator = self.store_validator(c.epoch)?;
                    validator.certs().verify_state_cert(&c).ok()
                });
            let Some(cert) =
                cert.filter(|c| c.claim().height == height && c.claim().commitment == commitment)
            else {
                continue;
            };
            if commitment == COMMITMENT_TREE {
                self.status.tree_certified = height.get();
                self.versions.certified(height);
            } else {
                self.status.certified = height.get();
            }
            self.certifier.adopt(cert);
        }
    }

    /// D-170: broadcasts reach the current epoch's validators.
    fn audience(&self) {
        let set = self.store.validator().certs().set();
        self.transport.set_audience(
            set.validators()
                .iter()
                .map(sagittarius_types::Validator::id),
        );
    }

    fn delta(&self) -> Duration {
        Duration::from_millis(self.genesis.timing().delta_ms)
    }

    /// Sends a sync request to a connected peer chosen by the fetch ID and
    /// arms its 4Δ deadline (D-68, D-84). With no peer connected, the fetch
    /// simply fails at its deadline, so retries are paced.
    fn fetch(&mut self, fetch: FetchId, kind: SyncKind) {
        // A validator asks its epoch's validators, who also have the block
        // tree; a follower asks any connected node (D-153).
        let set = self.store.validator().certs().set();
        let connected: Vec<ValidatorId> = self
            .transport
            .connected()
            .into_iter()
            .filter(|p| self.consensus.is_none() || set.index_of(p).is_some())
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
    /// D-223, the `faults` feature only: once armed, sign a second vote
    /// for another block in this vote's slot, past the safety journal, and
    /// send both to every peer.
    #[cfg(feature = "faults")]
    fn double_vote(&mut self, msg: &ConsensusMsg) {
        use sagittarius_types::Statement as _;
        let ConsensusMsg::Vote(vote) = msg else {
            return;
        };
        if !crate::faults::double_vote(vote.view) {
            return;
        }
        let block_id = crate::faults::other_block(vote.block_id);
        let statement = sagittarius_types::VoteStatement {
            context: *self.genesis.context(),
            epoch: vote.epoch,
            view: vote.view,
            block_id,
        };
        let second = sagittarius_types::Vote {
            block_id,
            signature: statement.sign_with(self.signer),
            ..*vote
        };
        tracing::warn!(
            epoch = vote.epoch.get(),
            view = vote.view.get(),
            "FAULT INJECTED: signed a second, conflicting vote (D-223)"
        );
        self.broadcast(&ConsensusMsg::Vote(*vote));
        self.broadcast(&ConsensusMsg::Vote(second));
    }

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
        let Some(consensus) = &self.consensus else {
            return;
        };
        let tree = consensus.state.tree();
        let ancestry: Vec<&ValidatedBlock> = tree
            .commit_path(parent)
            .map(|path| path.iter().filter_map(|id| tree.get(id)).collect())
            .unwrap_or_default();
        // D-173: a set change for the executed epoch goes first while none
        // is pending; a copy in a later block is refused as already pending
        // (D-162).
        let change = self
            .executor
            .system()
            .filter(|_| max_txs > 0)
            .and_then(|s| {
                self.set_changes
                    .for_block(s.epoch().get(), s.pending().is_some())
            })
            .map(<[u8]>::to_vec);
        let (mut max_txs, mut max_bytes) = match &change {
            Some(entry) => (
                max_txs.saturating_sub(1),
                max_bytes.saturating_sub(u32::try_from(entry.len()).unwrap_or(u32::MAX)),
            ),
            None => (max_txs, max_bytes),
        };
        // D-221: then the evidence held, but none an uncommitted ancestor
        // already carries.
        let mut evidence: Vec<Vec<u8>> = Vec::new();
        for (_, entry) in self.evidence.entries() {
            let size = u32::try_from(entry.len()).unwrap_or(u32::MAX);
            if max_txs == 0 || size > max_bytes {
                break;
            }
            if ancestry
                .iter()
                .any(|b| b.payload().transactions().iter().any(|t| t == entry))
            {
                continue;
            }
            evidence.push(entry.to_vec());
            max_txs -= 1;
            max_bytes -= size;
        }
        let rules = crate::entries::ExchangeRules {
            executor: &self.executor,
            context: *self.genesis.context(),
            limits: *self.genesis.limits(),
            verifier: &self.signatures,
            now: self.last_time,
        };
        let txs = self.mempool.reap_with(
            usize::try_from(max_txs).unwrap_or(usize::MAX),
            usize::try_from(max_bytes).unwrap_or(usize::MAX),
            consensus.state.current_view(),
            ancestry
                .iter()
                .flat_map(|b| b.payload().transactions().iter().map(Vec::as_slice)),
            &rules,
        );
        let entries: Vec<Vec<u8>> = change.into_iter().chain(evidence).chain(txs).collect();
        let payload = Payload::new(entries)
            .validate(self.genesis.limits())
            .unwrap_or_else(|_| self.empty.clone());
        self.pending
            .push_back(Input::BatchReady(request, payload, wall_clock()));
    }

    fn apply(&mut self, effect: Effect) -> Result<(), NodeError> {
        match effect {
            Effect::Send { to, msg } => {
                let msg = match msg {
                    ConsensusMsg::SyncResponse(mut response) => {
                        self.attach_certificates(&mut response);
                        ConsensusMsg::SyncResponse(response)
                    }
                    msg => msg,
                };
                #[cfg(feature = "faults")]
                self.double_vote(&msg);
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
            Effect::ServeCommitted { to, request } => self.serve_committed(to, &request),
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
                if let Some(result) = self.execute_finalized(&blocks)? {
                    self.pending
                        .push_back(Input::ExecutionApplied(commit, result));
                }
            }
            Effect::Halted(evidence) => {
                tracing::error!(?evidence, "halted on conflicting certificates (H1)");
                self.status.halted = true;
            }
            Effect::EpochClosed { closing } => self.begin_next_epoch(closing)?,
        }
        Ok(())
    }

    /// Executes finalized blocks in order: index, checkpoint, and sign the
    /// state root at certified heights; the last block's result.
    fn execute_finalized(
        &mut self,
        blocks: &[ValidatedBlock],
    ) -> Result<Option<ExecutionResult>, NodeError> {
        let mut last = None;
        for block in blocks {
            let result = self
                .executor
                .apply_committed(block)
                .map_err(|e| NodeError::Execution(e.to_string()))?;
            self.status.state_root = Some(result.state_root);
            self.status.tree_root = self.executor.exchange().map(|e| e.tree().root());
            self.record_committed(block, &result);
            self.checkpoint(block.height())?;
            keep_version(
                &mut self.versions,
                self.genesis,
                &self.executor,
                block.height(),
            );
            self.certify_own(block, &result)?;
            last = Some(result);
        }
        // D-173: a change is proposed only for the epoch it names, and only
        // while none is pending.
        if let Some(system) = self.executor.system() {
            self.set_changes
                .prune(system.epoch().get(), system.pending().is_some());
        }
        if !blocks.is_empty() {
            self.prune_evidence()?;
        }
        Ok(last)
    }

    /// D-165: the closing block is final and executed; begin the next epoch
    /// with the set execution chose, at view 0 on the closing block: as a
    /// validator if this node is in the set, else as a follower (D-153).
    fn begin_next_epoch(&mut self, closing: ParentRef) -> Result<(), NodeError> {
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
        self.follow = Follow::default();
        // D-206: the closing epoch's certificate normally forms here from
        // votes, or comes with a followed range; asked for if it has not
        // after 4Δ.
        self.links.fetch = None;
        self.status.epoch = set.epoch().get();
        self.detector
            .prune(EpochNumber::new(set.epoch().get().saturating_sub(1)));
        self.audience();
        self.look_for_missing_link(4 * self.delta());
        let root = ParentRef {
            round: Round::ZERO,
            ..closing
        };
        let was = self.consensus.is_some();
        self.consensus = consensus_for(self.genesis, &validator, self.me, &self.journal, root)?
            .map(|(engine, state)| Consensus { engine, state });
        tracing::info!(
            epoch = set.epoch().get(),
            root = closing.height.get(),
            validators = set.len(),
            validating = self.consensus.is_some(),
            "epoch started"
        );
        if self.consensus.is_none() {
            if was {
                tracing::warn!(
                    epoch = set.epoch().get(),
                    "not in the epoch's set: following from here (D-153)"
                );
            }
            self.next_epoch.clear();
            self.follow.poll_at = Some(Instant::now());
            return Ok(());
        }
        self.pending.push_back(Input::Start);
        for inbound in std::mem::take(&mut self.next_epoch) {
            self.receive(inbound)?;
        }
        Ok(())
    }
}

/// D-221, D-222: an evidence or registration entry's subject and ID when
/// executing it at block time `now` would take effect, else why not;
/// `None` when it is neither kind on a version 5 exchange.
fn check_pooled(
    executor: &Exec,
    genesis: &ValidatedGenesis,
    entry: &[u8],
    now: u64,
) -> Option<Result<(crate::evidence::Subject, TxId), &'static str>> {
    use sagittarius_types::{ENTRY_EVIDENCE, ENTRY_REGISTRATION};
    let (&kind, body) = entry.split_first()?;
    if !genesis.context().is_v5() {
        return None;
    }
    let context = genesis.context();
    match kind {
        ENTRY_EVIDENCE => Some(executor.check_evidence(body, now)?.and_then(|offender| {
            decode_exact_with::<sagittarius_types::Evidence>(body, &genesis.wire())
                .map(|e| ((kind, offender), e.id(&Blake3Hasher, context)))
                .map_err(|_| "malformed")
        })),
        ENTRY_REGISTRATION => Some(executor.check_registration(body)?.map(|r| {
            (
                (kind, r.validator(&Blake3IdScheme)),
                r.id(&Blake3Hasher, *context),
            )
        })),
        _ => None,
    }
}

/// D-218: the signed proposal, vote or state claim a message carries.
fn signed_statement(
    msg: &ConsensusMsg,
    context: &sagittarius_types::ProtocolContext,
) -> Option<crate::evidence::Signed> {
    use crate::evidence::Signed;
    use sagittarius_types::{ClaimBody, ClaimOrBlock, Slot};
    Some(match msg {
        ConsensusMsg::Proposal(p) => {
            let header = &p.block.header;
            Signed {
                epoch: header.epoch,
                signer: header.proposer,
                slot: Slot::Proposal(header.round),
                what: ClaimOrBlock::Block(header.id(&Blake3Hasher, context)),
                signature: p.signature,
            }
        }
        ConsensusMsg::Vote(v) => Signed {
            epoch: v.epoch,
            signer: v.voter,
            slot: Slot::Vote(v.view),
            what: ClaimOrBlock::Block(v.block_id),
            signature: v.signature,
        },
        ConsensusMsg::StateVote(v) => Signed {
            epoch: v.epoch,
            signer: v.voter,
            slot: Slot::State(v.claim.height, v.claim.commitment),
            what: ClaimOrBlock::Claim(ClaimBody {
                block_id: v.claim.block_id,
                state_root: v.claim.state_root,
                next_set_hash: v.claim.next_set_hash,
            }),
            signature: v.signature,
        },
        _ => return None,
    })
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
    /// D-206: a link no peer serves is asked for after 8Δ, then doubling,
    /// never more often than every 256Δ.
    #[test]
    fn missing_links_are_asked_for_less_and_less_often() {
        let delta = Duration::from_millis(250);
        let waits: Vec<u128> = (1..=9)
            .map(|tries| super::link_backoff(delta, tries).as_millis())
            .collect();
        assert_eq!(
            waits,
            [
                2_000, 4_000, 8_000, 16_000, 32_000, 64_000, 64_000, 64_000, 64_000
            ]
        );
        assert_eq!(super::link_backoff(delta, u32::MAX), 256 * delta);
    }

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
        let (senders, _, ids) =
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

    /// D-170: each peer has its own budgets: a burst, then a refusal, then
    /// tokens again as time passes; checkpoint offers are scarcer.
    #[test]
    fn serve_budgets_are_per_peer_and_refill() {
        let (a, b) = (
            ValidatorId::new(Digest::new([1; 32])),
            ValidatorId::new(Digest::new([2; 32])),
        );
        let now = Instant::now();
        let mut limits = ServeLimits::default();
        for _ in 0..SYNC_BURST {
            assert!(limits.allow(a, false, now));
        }
        assert!(!limits.allow(a, false, now), "the burst is spent");
        assert!(limits.allow(b, false, now), "another peer has its own");
        assert!(limits.allow(a, true, now), "offers have their own budget");
        assert!(limits.allow(a, true, now));
        assert!(!limits.allow(a, true, now));
        // 64 a second: one more after about 16 ms, a full burst after a second.
        let later = now + Duration::from_millis(20);
        assert!(limits.allow(a, false, later));
        assert!(!limits.allow(a, false, later));
        let much_later = now + Duration::from_secs(2);
        for _ in 0..SYNC_BURST {
            assert!(limits.allow(a, false, much_later));
        }
        assert!(!limits.allow(a, false, much_later), "never above the burst");
        // Offers: four a minute.
        assert!(!limits.allow(a, true, now + Duration::from_secs(10)));
        assert!(limits.allow(a, true, now + Duration::from_secs(16)));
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
        let (_, _, ids) = index.add(&blocks[0], &result, net.genesis());
        assert_eq!(ids, vec![id]);
        assert_eq!(index.txs[&id], (1, Some(time), Receipt::Applied.to_bytes()));
    }
}
