//! The consensus reducer (E2.4): `transition(state, input) -> (state, effects)`.
//!
//! It wires the logical pacemaker, the safety rules, and the block tree to
//! the transition table in `docs/protocol.md`. Every input is processed to
//! completion and returns its effects in the order the runtime must carry them
//! out. The reducer reads no clock (clock readings arrive with the inputs that
//! need them, D-156), performs no I/O, and draws no randomness;
//! signature verification is deterministic and happens here, signing never
//! does (it is the `SignAuthorized` effect).

use std::collections::{BTreeMap, BTreeSet};

use sagittarius_pacemaker::{Action, Entry, Env, LeaderSchedule, Pacemaker, PacemakerConfig};
use sagittarius_safety::{
    Authorization, DurableIntent, HaltEvidence, Recovered, Refusal, SafetyIntent, SafetyRecord,
    SafetyRules, Signed,
};
use sagittarius_types::{
    Block, BlockHeader, BlockId, BlockValidator, CommitId, CommitProof, ConsensusMsg, Encode,
    ExecutionResult, FetchId, Hasher, Height, InlinePayload, IntentId, JournalSequence,
    MAX_CLOCK_AHEAD, Millis, NewView, ParentCertificate, ParentRef, Payload, Proposal,
    QuorumCertificate, RequestId, Round, SignatureBytes, SyncKind, SyncRequest, SyncResponse,
    Timeout, TimeoutMsg, TimerId, Timing, TimingError, ValidatedBlock, ValidatedProposal,
    ValidatorId, VerifiedParent, VerifiedQc, VerifiedTc, VerifiedVote, Verifier,
};

use crate::reputation::{Activity, ChainMeta, Reputation, on_track_leader};
use crate::tree::{BlockTree, TreeEvents, TreeLimits};
use crate::votes::VoteCollector;

/// Views above the current one for which this node, as the next leader,
/// still collects votes (D-44). Older views are dropped on view entry.
pub const VOTE_WINDOW: u64 = 2;

/// Everything the reducer reacts to. Each asynchronous completion carries the
/// correlation ID of the effect that requested it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    /// Boot or restart: resume the recovered safety intent and enter the first
    /// view. Inputs before `Start` are processed but no view is entered.
    Start,
    /// A decoded message from `from`. Every signature and certificate in it is
    /// verified here; sender authentication is the transport's job (M4).
    /// `now` is the runtime's clock when the message was taken in (D-156),
    /// for the vote rule on block timestamps (D-138).
    Message {
        from: ValidatorId,
        msg: ConsensusMsg,
        now: Millis,
    },
    TimerExpired(TimerId),
    /// The payload asked for by `RequestBatch`, and the runtime's clock when
    /// it was ready: the proposal's timestamp from version 2 (D-138).
    BatchReady(RequestId, InlinePayload, Millis),
    SafetyPersisted(IntentId, JournalSequence),
    /// The journal append failed: signing stops until restart.
    SafetyPersistFailed(IntentId),
    SignatureReady(IntentId, SignatureBytes),
    /// A fetch got no usable answer (timeout, unreachable peer).
    FetchFailed(FetchId),
    FinalityPersisted(CommitId),
    ExecutionApplied(CommitId, ExecutionResult),
}

/// Everything the reducer asks the runtime to do, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    Send {
        to: ValidatorId,
        msg: ConsensusMsg,
    },
    /// To every other validator; the reducer has already applied its own copy.
    Broadcast(ConsensusMsg),
    /// Send `SyncRequest { request_id: fetch, Ancestors { block_id, max } }` to a
    /// peer; the `SyncResponse` comes back as a message.
    FetchAncestors {
        fetch: FetchId,
        block_id: BlockId,
        max: u32,
    },
    /// Send `SyncRequest { request_id: fetch, Committed { from_height, max } }`
    /// to a peer (D-60); the range comes back as a `SyncResponse`. The runtime
    /// reports `FetchFailed` if no response arrives in time (D-68).
    FetchCommitted {
        fetch: FetchId,
        from_height: Height,
        max: u32,
    },
    /// Answer a committed-range request from storage (D-66): blocks from
    /// `from_height` to a batch tip, then the tip's child, with the child's
    /// QC as `tip_qc`.
    ServeCommitted {
        to: ValidatorId,
        request: SyncRequest,
    },
    /// Ask the mempool for a payload; it comes back as `BatchReady`. The
    /// block is meant to extend `parent` (the `high_qc` block when asked),
    /// so the payload continues that chain (D-144).
    RequestBatch {
        request: RequestId,
        parent: BlockId,
        max_txs: u32,
        max_bytes: u32,
    },
    ArmTimer {
        timer: TimerId,
        duration_ms: u64,
    },
    CancelTimer(TimerId),
    /// Append `record` to the safety journal; acknowledge with `SafetyPersisted`.
    PersistSafety {
        intent: IntentId,
        record: SafetyRecord,
    },
    /// Sign the durable statement; return it with `SignatureReady`.
    SignAuthorized(DurableIntent),
    /// Atomically persist the finalized blocks; acknowledge with `FinalityPersisted`.
    PersistFinality {
        commit: CommitId,
        record: FinalityRecord,
    },
    /// Apply the finalized blocks, in order, after their finality is durable.
    ApplyCommitted {
        commit: CommitId,
        blocks: Vec<ValidatedBlock>,
    },
    /// H1: the node stopped voting, proposing, and timing out. For operators.
    /// Emitted again at `Start` when the recovered safety state holds a halt.
    Halted(HaltEvidence),
    /// The epoch's closing block `closing` is final and durable, and handed
    /// to execution just before (D-151 B2, D-165): this reducer no longer
    /// proposes, votes or times out. Once execution has applied `closing`,
    /// the runtime starts the next epoch's reducer on it.
    EpochClosed {
        closing: ParentRef,
    },
}

/// What a finality batch stores: the blocks, in ascending height, and the
/// commit rule's evidence (C1): `tip_qc` certifies the last block in view
/// `v`, `child` extends it in round `v + 1`, and `child_qc` certifies `child`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FinalityRecord {
    pub blocks: Vec<ValidatedBlock>,
    pub tip_qc: VerifiedQc,
    pub child: Box<ValidatedBlock>,
    pub child_qc: VerifiedQc,
    /// Suffix blocks between the batch's last block and the committed one,
    /// at an epoch's boundary (D-151 B1, D-168); empty otherwise.
    pub bridge: Vec<ValidatedBlock>,
}

impl FinalityRecord {
    /// The proof storage keeps with the batch (D-65).
    pub fn proof(&self) -> CommitProof {
        CommitProof {
            tip_qc: self.tip_qc.clone(),
            child: (*self.child).clone(),
            child_qc: self.child_qc.clone(),
            bridge: self.bridge.clone(),
        }
    }
}

/// Lock refusals kept for inspection (the most recent ones).
const LOCK_REFUSALS_KEPT: usize = 64;

/// Range fetch IDs have the top bit set, so they never collide with the
/// tree's ancestor fetch IDs.
const RANGE_FETCH: u64 = 1 << 63;
/// Timer IDs of QC relays (D-98) have the top bit set; the pacemaker's
/// count up from 1 and never reach it.
const RELAY_TIMER: u64 = 1 << 63;
/// Timer IDs of a leader's wait for at-risk votes (D-103): bit 62.
const GRACE_TIMER: u64 = 1 << 62;

/// Result of one transition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transition {
    pub state: ConsensusState,
    pub effects: Vec<Effect>,
}

/// What an in-flight safety intent will become once signed.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Purpose {
    Vote,
    Timeout,
    Proposal {
        block: Box<ValidatedBlock>,
        entry_tc: Option<VerifiedTc>,
    },
    /// The halt record; nothing to sign.
    Halt,
    /// A recovered proposal whose block is gone: its signature is dropped.
    Discard,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Proposing {
    view: Round,
    request: RequestId,
    payload: Option<InlinePayload>,
    /// D-103: set indices whose vote for `view - 1` the leader still waits
    /// for (until the grace timer fires).
    waiting: BTreeSet<usize>,
}

/// One validator's consensus state. Plain data: cloning it and replaying the
/// same inputs gives the same effects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsensusState {
    self_id: ValidatorId,
    pacemaker: Pacemaker,
    safety: SafetyRules,
    tree: BlockTree,
    votes: VoteCollector,
    intents: BTreeMap<IntentId, Purpose>,
    /// The recovered intent, released on `Start`.
    resume: Option<DurableIntent>,
    proposing: Option<Proposing>,
    /// Own signed timeouts, kept for retransmission (current view only).
    own_timeouts: BTreeMap<Round, Timeout>,
    /// Outstanding fetches and their target blocks.
    fetches: BTreeMap<FetchId, BlockId>,
    /// The committed-range fetch in flight (D-60), at most one.
    range: Option<FetchId>,
    next_range: u64,
    /// The highest proposal height seen; range sync runs while it is more
    /// than half a sync window above the finality tip (D-67).
    range_target: Height,
    /// After a range that committed nothing, range sync waits for a
    /// proposal above this height.
    range_paused: Height,
    /// A message from a later epoch arrived: this epoch is closed elsewhere,
    /// so range sync runs up to the boundary (D-151 B3).
    epoch_ahead: bool,
    /// Finality batches handed to storage, in order.
    finality: BTreeMap<CommitId, (BlockId, Vec<ValidatedBlock>)>,
    /// The tip of the last batch handed to storage (or the committed tip).
    finality_tip: ParentRef,
    next_commit: CommitId,
    next_request: RequestId,
    /// The last execution result reported.
    applied: Option<ExecutionResult>,
    halt: Option<HaltEvidence>,
    /// The epoch's closing block, once final (D-151 B2): the reducer stops
    /// acting in the epoch.
    closed: Option<ParentRef>,
    started: bool,
    /// QCs this node formed as the second collector (D-98), by view, waiting
    /// Δ to see whether the first collector moved the view on.
    relays: BTreeMap<Round, VerifiedQc>,
    /// D-103: the newest view each validator (by set index) sent this node a
    /// vote for, late ones included.
    heard: BTreeMap<usize, Round>,
    /// D-103: the views this node last formed a QC for, newest last (two).
    collected: Vec<Round>,
    /// D-102: the highest round of a valid proposal seen.
    proposal_seen: Round,
    /// Rounds of valid proposals this node refused because their justify
    /// was below its lock. After GST an honest leader's proposal must never
    /// be among them: that is what the leader wait (and D-69) guarantee.
    lock_refusals: Vec<Round>,
    /// The latest clock reading from the runtime (D-156), never decreasing.
    clock: Millis,
    /// Rounds of valid proposals this node did not vote for because their
    /// timestamp was more than `MAX_CLOCK_AHEAD` ahead of its clock (D-138),
    /// newest last.
    clock_refusals: Vec<Round>,
}

impl ConsensusState {
    /// State for a validator whose safety journal was recovered into
    /// `recovered` and whose finalized chain ends at `committed` (genesis on
    /// first boot).
    pub fn new(
        recovered: Recovered,
        genesis_id: BlockId,
        committed: ParentRef,
        timing: Timing,
        limits: TreeLimits,
    ) -> Result<Self, TimingError> {
        Self::for_epoch(
            recovered,
            VerifiedParent::Genesis { genesis_id },
            committed,
            timing,
            limits,
        )
    }

    /// State for an epoch whose first block is justified by `root_cert`
    /// (D-166): genesis for epoch 0, else the epoch start on its root, the
    /// closing block of the epoch before, which `committed` then is.
    pub fn for_epoch(
        recovered: Recovered,
        root_cert: VerifiedParent,
        committed: ParentRef,
        timing: Timing,
        limits: TreeLimits,
    ) -> Result<Self, TimingError> {
        let Recovered { rules, resume } = recovered;
        let self_id = rules.config().self_id();
        // H1 survives a restart: a durable halt keeps the node halted until
        // an operator acts (D-23).
        let halt = rules.durable().halt().cloned();
        let mut intents = BTreeMap::new();
        if let Some(durable) = &resume {
            let purpose = match durable.authorization() {
                Authorization::Vote(_) => Purpose::Vote,
                Authorization::Timeout(_) => Purpose::Timeout,
                Authorization::Proposal(_) | Authorization::Nothing => Purpose::Discard,
            };
            intents.insert(durable.id(), purpose);
        }
        Ok(Self {
            self_id,
            pacemaker: Pacemaker::new(PacemakerConfig::new(timing, self_id)?),
            safety: rules,
            tree: BlockTree::rooted_at_epoch(root_cert, committed, limits),
            votes: VoteCollector::default(),
            intents,
            resume,
            proposing: None,
            own_timeouts: BTreeMap::new(),
            fetches: BTreeMap::new(),
            range: None,
            next_range: 0,
            range_target: committed.height,
            range_paused: committed.height,
            epoch_ahead: false,
            finality: BTreeMap::new(),
            finality_tip: committed,
            next_commit: CommitId::new(1),
            next_request: RequestId::new(1),
            applied: None,
            halt,
            closed: None,
            started: false,
            lock_refusals: Vec::new(),
            clock: Millis::ZERO,
            clock_refusals: Vec::new(),
            relays: BTreeMap::new(),
            heard: BTreeMap::new(),
            collected: Vec::new(),
            proposal_seen: Round::ZERO,
        })
    }

    /// D-103: the committed root's proposer and activity, for a node that
    /// starts above genesis; see [`Activity::from_chain`].
    #[must_use]
    pub fn with_root_activity(mut self, proposer: Option<ValidatorId>, activity: Activity) -> Self {
        self.tree.set_root_meta(proposer, activity);
        self
    }

    /// [`ConsensusState::with_root_activity`] from the finalized blocks
    /// ending at the committed root: its last [`crate::WINDOW`] or more, in height
    /// order (all of them when the chain is shorter).
    #[must_use]
    pub fn with_recent_chain(self, recent: &[ValidatedBlock]) -> Self {
        let proposer = recent.last().map(|b| b.header().proposer);
        self.with_root_activity(proposer, Activity::from_chain(recent))
    }

    pub fn self_id(&self) -> ValidatorId {
        self.self_id
    }

    pub fn current_view(&self) -> Round {
        self.pacemaker.current_view()
    }

    pub fn pacemaker(&self) -> &Pacemaker {
        &self.pacemaker
    }

    pub fn safety(&self) -> &SafetyRules {
        &self.safety
    }

    pub fn tree(&self) -> &BlockTree {
        &self.tree
    }

    pub fn halt(&self) -> Option<&HaltEvidence> {
        self.halt.as_ref()
    }

    /// The epoch's closing block, once it is final (D-151 B2).
    pub fn closed(&self) -> Option<ParentRef> {
        self.closed
    }

    /// The tip of the finalized chain as acknowledged by storage.
    pub fn committed(&self) -> ParentRef {
        self.tree.committed()
    }

    pub fn last_applied(&self) -> Option<&ExecutionResult> {
        self.applied.as_ref()
    }

    /// Rounds whose valid proposal was refused for being below the lock
    /// (the most recent 64), in the order refused.
    pub fn lock_refusals(&self) -> &[Round] {
        &self.lock_refusals
    }

    /// Rounds of proposals refused for a timestamp too far ahead (D-138).
    pub fn clock_refusals(&self) -> &[Round] {
        &self.clock_refusals
    }

    /// The latest clock reading the runtime handed in.
    pub fn clock(&self) -> Millis {
        self.clock
    }

    fn observe_clock(&mut self, now: Millis) {
        self.clock = self.clock.max(now);
    }

    /// Buffered votes, for resource checks.
    pub fn buffered_votes(&self) -> usize {
        self.votes.len()
    }
}

/// The reducer's fixed collaborators for one epoch: block and certificate
/// validation, and the leader schedule. Shared by every node in a simulation.
/// Owns its epoch's block validator and leader schedule (D-165), so a
/// runtime can keep one per epoch.
pub struct Engine<H, V, L> {
    validator: BlockValidator<H, V>,
    leaders: L,
}

impl<H: Hasher, V: Verifier, L: LeaderSchedule> Engine<H, V, L> {
    pub fn new(validator: &BlockValidator<H, V>, leaders: L) -> Self {
        Self {
            validator: validator.clone(),
            leaders,
        }
    }

    /// The block validator of this engine's epoch.
    pub fn validator(&self) -> &BlockValidator<H, V> {
        &self.validator
    }

    pub fn leaders(&self) -> &L {
        &self.leaders
    }

    /// The pure form: consumes the state and returns the next one.
    pub fn transition(&self, mut state: ConsensusState, input: Input) -> Transition {
        let effects = self.step(&mut state, input);
        Transition { state, effects }
    }

    /// The same transition in place.
    pub fn step(&self, st: &mut ConsensusState, input: Input) -> Vec<Effect> {
        let mut out = Vec::new();
        match input {
            Input::Start => self.start(st, &mut out),
            Input::Message { from, msg, now } => {
                st.observe_clock(now);
                self.on_message(st, from, msg, &mut out);
            }
            Input::TimerExpired(timer) if timer.get() & RELAY_TIMER != 0 => {
                Self::relay_qc(st, Round::new(timer.get() & !RELAY_TIMER), &mut out);
            }
            Input::TimerExpired(timer) if timer.get() & GRACE_TIMER != 0 => {
                let view = Round::new(timer.get() & !GRACE_TIMER);
                if let Some(p) = &mut st.proposing
                    && p.view == view
                {
                    p.waiting.clear();
                    self.try_build_proposal(st, &mut out);
                }
            }
            Input::TimerExpired(timer) => {
                let actions = st.pacemaker.on_timer(timer);
                self.pacemaker_actions(st, actions, &mut out);
            }
            Input::BatchReady(request, payload, now) => {
                st.observe_clock(now);
                self.on_batch(st, request, payload, &mut out);
            }
            Input::SafetyPersisted(intent, sequence) => {
                Self::on_persisted(st, intent, sequence, &mut out);
            }
            Input::SafetyPersistFailed(intent) => {
                let _ = st.safety.persist_failed(intent);
                if st.safety.is_failed() {
                    st.intents.clear();
                }
            }
            Input::SignatureReady(intent, signature) => {
                self.on_signature(st, intent, signature, &mut out);
            }
            Input::FetchFailed(fetch) if st.range == Some(fetch) => {
                st.range = None;
                self.range_sync(st, &mut out);
            }
            Input::FetchFailed(fetch) => {
                st.fetches.remove(&fetch);
                let events = st.tree.fetch_failed(fetch);
                self.tree_events(st, events, &mut out);
            }
            Input::FinalityPersisted(commit) => self.on_finality(st, commit, &mut out),
            Input::ExecutionApplied(_, result) => st.applied = Some(result),
        }
        out
    }

    fn view_leaders<'s>(&'s self, tree: &'s BlockTree) -> ViewLeaders<'s, L> {
        ViewLeaders {
            schedule: &self.leaders,
            set: self.validator.certs().set(),
            tree,
        }
    }

    fn env<'s>(&'s self, leaders: &'s ViewLeaders<'s, L>) -> Env<'s, ViewLeaders<'s, L>, V> {
        Env {
            leaders,
            certs: self.validator.certs(),
        }
    }

    fn rule(&self) -> Reputation<'_, L> {
        Reputation {
            schedule: &self.leaders,
            set: self.validator.certs().set(),
        }
    }

    /// D-13: the leader of a view entered by timeout certificate.
    fn leader(&self, view: Round) -> ValidatorId {
        self.leaders.leader(view)
    }

    /// D-102: the on-track leader of `view`, whose parent is block `parent`;
    /// `None` if the block is not known.
    fn on_track(&self, tree: &BlockTree, view: Round, parent: &BlockId) -> Option<ValidatorId> {
        let meta = tree.chain_meta(parent)?;
        Some(on_track_leader(
            &self.leaders,
            self.validator.certs().set(),
            view,
            &meta,
        ))
    }

    fn start(&self, st: &mut ConsensusState, out: &mut Vec<Effect>) {
        if st.started {
            return;
        }
        st.started = true;
        if let Some(durable) = st.resume.take() {
            out.push(Effect::SignAuthorized(durable));
        }
        // The lock is the best certificate known after a restart.
        if let VerifiedParent::Quorum(qc) = st.safety.durable().locked_qc().clone() {
            let events = st.tree.observe_qc(&qc);
            self.tree_events(st, events, out);
        }
        // Restarted halted (H1): say so again, and leave the pacemaker
        // stopped, so no timer, view change, proposal, vote or timeout
        // follows. Committed history and sync answers continue.
        if let Some(evidence) = &st.halt {
            out.push(Effect::Halted(evidence.clone()));
            let actions = st.pacemaker.halt();
            self.pacemaker_actions(st, actions, out);
            return;
        }
        let high_qc = st.tree.high_qc().clone();
        let leaders = self.view_leaders(&st.tree);
        let actions = st.pacemaker.start(&high_qc, &self.env(&leaders));
        self.pacemaker_actions(st, actions, out);
    }

    // ----- messages ------------------------------------------------------

    fn on_message(
        &self,
        st: &mut ConsensusState,
        from: ValidatorId,
        msg: ConsensusMsg,
        out: &mut Vec<Effect>,
    ) {
        let certs = self.validator.certs();
        match msg {
            // D-87: transaction gossip is the runtime's mempool's business;
            // state votes, checkpoint sync and set-change gossip are the
            // runtime's (D-127, D-130, D-173), and so is wallet entry gossip
            // (D-214).
            ConsensusMsg::Transactions(_)
            | ConsensusMsg::StateVote(_)
            | ConsensusMsg::SnapshotRequest(_)
            | ConsensusMsg::SnapshotResponse(_)
            | ConsensusMsg::SetChange(_)
            | ConsensusMsg::Entries(_) => {}
            // D-151 B3: a later epoch's message is not for this reducer, but
            // it shows that this epoch closed: fetch up to the closing block.
            _ if msg.epoch().is_some_and(|epoch| epoch > certs.set().epoch()) => {
                if let Some(boundary) = self.validator.boundary() {
                    st.epoch_ahead = true;
                    st.range_target = st.range_target.max(boundary);
                    self.range_sync(st, out);
                }
            }
            ConsensusMsg::Proposal(proposal) => {
                if proposal.block.header.height > st.range_target {
                    st.range_target = proposal.block.header.height;
                    self.range_sync(st, out);
                }
                let events = st
                    .tree
                    .receive_proposal(*proposal, &self.rule(), &self.validator);
                self.tree_events(st, events, out);
            }
            ConsensusMsg::Vote(vote) => {
                if let Ok(vote) = certs.verify_vote(&vote) {
                    self.collect_vote(st, vote, out);
                }
            }
            ConsensusMsg::Timeout(TimeoutMsg { timeout, high_qc }) => {
                // D-69: T1 on the sender's highest QC first, so a node that
                // missed it (lost before GST) catches up to the sender's view.
                if let ParentCertificate::Quorum(qc) = &high_qc
                    && let Ok(qc) = certs.verify_qc(qc)
                {
                    let events = st.tree.observe_qc(&qc);
                    self.tree_events(st, events, out);
                }
                if let Ok(timeout) = certs.verify_timeout(&timeout) {
                    let leaders = self.view_leaders(&st.tree);
                    let actions = st.pacemaker.on_timeout(&timeout, &self.env(&leaders));
                    self.pacemaker_actions(st, actions, out);
                }
            }
            ConsensusMsg::TimeoutCertificate(tc) => {
                if let Ok(tc) = certs.verify_tc(&tc) {
                    let leaders = self.view_leaders(&st.tree);
                    let actions = st.pacemaker.on_tc(&tc, &self.env(&leaders));
                    self.pacemaker_actions(st, actions, out);
                }
            }
            // N1: only the view's leader uses a NewView.
            // T1 on the certificate for every receiver: the next leader
            // gathers `high_qc` (P1), and a relayed QC (D-98) moves the
            // others on to the view after it.
            ConsensusMsg::NewView(new_view) => {
                if let Ok(verified) = certs.verify_new_view(&new_view)
                    && let VerifiedParent::Quorum(qc) = verified.high_qc()
                {
                    let events = st.tree.observe_qc(qc);
                    self.tree_events(st, events, out);
                }
            }
            ConsensusMsg::SyncRequest(request) => self.answer_sync(st, from, &request, out),
            ConsensusMsg::SyncResponse(response)
                if st.range == Some(FetchId::new(response.request_id.get())) =>
            {
                self.on_range(st, response, out);
            }
            ConsensusMsg::SyncResponse(response) => self.on_sync_response(st, response, out),
        }
    }

    /// The validators a vote for `view` on `block` goes to (D-98, D-102):
    /// the on-track leader of `view + 1` after that block, and the D-13
    /// leader of `view + 2`, who leads that view if `view + 1` times out.
    fn vote_targets(&self, st: &ConsensusState, view: Round, block: &BlockId) -> Vec<ValidatorId> {
        let mut targets = Vec::with_capacity(2);
        let Some(next) = view.checked_next() else {
            return targets;
        };
        if let Some(leader) = self.on_track(&st.tree, next, block) {
            targets.push(leader);
        }
        if let Some(after) = next.checked_next() {
            let leader = self.leader(after);
            if !targets.contains(&leader) {
                targets.push(leader);
            }
        }
        // D-102: the block's proposer, which is alive, also collects and
        // relays, so a view whose next two leaders are down keeps its QC.
        if let Some(proposer) = st.tree.get(block).map(|b| b.header().proposer)
            && !targets.contains(&proposer)
        {
            targets.push(proposer);
        }
        targets
    }

    /// Q1, with D-98 and D-102: votes for views near the current one are
    /// kept whoever leads next, since the on-track leader of `view + 1` is
    /// known only with the voted block; [`Self::try_form_qc`] decides.
    fn collect_vote(&self, st: &mut ConsensusState, vote: VerifiedVote, out: &mut Vec<Effect>) {
        let view = vote.view();
        let current = st.pacemaker.current_view();
        let heard = st.heard.entry(vote.index()).or_insert(view);
        *heard = (*heard).max(view);
        if view.get() > current.get().saturating_add(VOTE_WINDOW)
            || view.get().saturating_add(2) < current.get()
        {
            return;
        }
        let index = vote.index();
        let block = vote.block_id();
        if !st.votes.add(vote, self.validator.certs().set()) {
            return;
        }
        self.try_form_qc(st, view, &block, out);
        // D-103: a leader waiting for this vote may propose now.
        if let Some(p) = &mut st.proposing
            && view.checked_next() == Some(p.view)
            && p.waiting.remove(&index)
            && p.waiting.is_empty()
        {
            self.try_build_proposal(st, out);
        }
    }

    /// Forms QC(`view`) for `block` once its votes reach quorum, if this node
    /// collects them: as the on-track leader of `view + 1` after `block`
    /// (from one view below its current view on), or as the D-13 leader of
    /// `view + 2` (up to two views below), which relays it if the first
    /// collector does not move the view on (D-98).
    fn try_form_qc(
        &self,
        st: &mut ConsensusState,
        view: Round,
        block: &BlockId,
        out: &mut Vec<Effect>,
    ) {
        if st.votes.is_formed(view) {
            return;
        }
        let current = st.pacemaker.current_view();
        let Some(next) = view.checked_next() else {
            return;
        };
        let first = next >= current && self.on_track(&st.tree, next, block) == Some(st.self_id);
        let second = view.get().saturating_add(2) >= current.get()
            && next
                .checked_next()
                .is_some_and(|after| self.leader(after) == st.self_id);
        let proposer = next >= current
            && st
                .tree
                .get(block)
                .is_some_and(|b| b.header().proposer == st.self_id);
        if !(first || second || proposer) {
            return;
        }
        let certs = self.validator.certs();
        let Some(votes) = st.votes.all(view, block, certs.set()) else {
            return;
        };
        let Ok(qc) = certs.assemble_qc(&votes) else {
            return;
        };
        st.votes.mark_formed(view);
        st.collected.push(view);
        if st.collected.len() > 2 {
            st.collected.remove(0);
        }
        if !first {
            st.relays.insert(view, qc.clone());
            out.push(Effect::ArmTimer {
                timer: TimerId::new(RELAY_TIMER | view.get()),
                duration_ms: st.pacemaker.config().timing().timing().delta_ms,
            });
        }
        let events = st.tree.observe_qc(&qc);
        self.tree_events(st, events, out);
    }

    /// D-98: Δ after forming QC(`view`) as the second collector, if the view
    /// has not moved past `view + 1` (the first collector, the leader of
    /// `view + 1`, did not propose), broadcast the QC in a `NewView` so every
    /// node enters `view + 1` now instead of timing out `view` first.
    fn relay_qc(st: &mut ConsensusState, view: Round, out: &mut Vec<Effect>) {
        let Some(qc) = st.relays.remove(&view) else {
            return;
        };
        st.relays = st.relays.split_off(&view);
        let Some(next) = view.checked_next() else {
            return;
        };
        if st.pacemaker.current_view() <= next && st.halt.is_none() {
            out.push(Effect::Broadcast(ConsensusMsg::NewView(NewView {
                view: next,
                high_qc: ParentCertificate::Quorum(qc.qc().clone()),
            })));
        }
    }

    /// D-67: while the newest proposal seen is more than half a sync window
    /// above the finality tip, keep one committed-range fetch in flight.
    fn range_sync(&self, st: &mut ConsensusState, out: &mut Vec<Effect>) {
        let max = self.validator.limits().max_sync_blocks;
        let tip = st.finality_tip.height;
        // Behind a closed epoch, any gap counts, and each later-epoch message
        // may retry (another peer) until the closing block is final.
        let closing = st.epoch_ahead
            && st.closed.is_none()
            && self.validator.boundary().is_some_and(|b| tip < b);
        if st.range.is_some()
            || st.halt.is_some()
            || (!closing
                && (st.range_target <= st.range_paused
                    || st.range_target.get() <= tip.get().saturating_add(u64::from(max / 2))))
        {
            return;
        }
        let Some(from_height) = tip.checked_next() else {
            return;
        };
        let fetch = FetchId::new(RANGE_FETCH | st.next_range);
        st.next_range = (st.next_range + 1) & !RANGE_FETCH;
        st.range = Some(fetch);
        out.push(Effect::FetchCommitted {
            fetch,
            from_height,
            max,
        });
    }

    /// D-60: a committed range ends with the batch tip's child, and `tip_qc`
    /// is the child's QC. Verified blocks enter the tree and the child's QC
    /// is observed, so the ordinary C1 check decides what commits. A range
    /// that commits nothing stops range sync until a higher proposal.
    fn on_range(&self, st: &mut ConsensusState, response: SyncResponse, out: &mut Vec<Effect>) {
        st.range = None;
        let before = st.finality_tip.height;
        let child_qc = response
            .tip_qc
            .as_ref()
            .and_then(|qc| self.validator.certs().verify_qc(qc).ok())
            .filter(|qc| {
                response
                    .blocks
                    .iter()
                    .max_by_key(|b| b.header.height)
                    .is_some_and(|b| self.validator.block_id(&b.header) == qc.block_id())
            });
        if let Some(child_qc) = child_qc {
            let events = st
                .tree
                .receive_committed(response.blocks, &self.rule(), &self.validator);
            self.tree_events(st, events, out);
            let events = st.tree.observe_qc(&child_qc);
            self.tree_events(st, events, out);
        }
        if st.finality_tip.height == before {
            st.range_paused = st.range_target;
        } else {
            self.range_sync(st, out);
        }
    }

    fn answer_sync(
        &self,
        st: &ConsensusState,
        from: ValidatorId,
        request: &SyncRequest,
        out: &mut Vec<Effect>,
    ) {
        // D-66: committed ranges must end in a commit proof, which storage
        // keeps for every batch; the tree only has a recent window.
        if let SyncKind::Committed { .. } = request.kind {
            out.push(Effect::ServeCommitted {
                to: from,
                request: *request,
            });
            return;
        }
        let max = usize::try_from(
            request
                .kind
                .max()
                .min(self.validator.limits().max_sync_blocks),
        )
        .unwrap_or(0);
        let blocks: Vec<&ValidatedBlock> = match request.kind {
            SyncKind::Ancestors { block_id, .. } => {
                // D-76: newest first, as many as fit under the byte cap.
                let cap = self.validator.limits().max_sync_response_bytes();
                let mut used = 0u64;
                st.tree
                    .ancestors(&block_id)
                    .into_iter()
                    .take(max)
                    .take_while(|b| {
                        used += b.to_block().to_canonical_bytes().len() as u64;
                        used <= cap
                    })
                    .collect()
            }
            SyncKind::Committed { from_height, .. } => {
                let mut chain = st.tree.ancestors(&st.tree.committed().id);
                chain.reverse();
                chain
                    .into_iter()
                    .filter(|b| b.height() >= from_height)
                    .take(max)
                    .collect()
            }
        };
        let tip_qc: Option<QuorumCertificate> = blocks
            .last()
            .and_then(|b| st.tree.certificate(&b.id()))
            .map(|qc| qc.qc().clone());
        out.push(Effect::Send {
            to: from,
            msg: ConsensusMsg::SyncResponse(SyncResponse {
                request_id: request.request_id,
                blocks: blocks.into_iter().map(ValidatedBlock::to_block).collect(),
                tip_qc,
                certificates: Vec::new(),
            }),
        });
    }

    fn on_sync_response(
        &self,
        st: &mut ConsensusState,
        response: SyncResponse,
        out: &mut Vec<Effect>,
    ) {
        let events = st
            .tree
            .receive_fetched(response.blocks, &self.rule(), &self.validator);
        self.tree_events(st, events, out);
        if let Some(qc) = response.tip_qc
            && let Ok(qc) = self.validator.certs().verify_qc(&qc)
        {
            let events = st.tree.observe_qc(&qc);
            self.tree_events(st, events, out);
        }
        // The request ID is the fetch ID (`FetchAncestors`). If the response
        // did not deliver the target, try again elsewhere.
        let fetch = FetchId::new(response.request_id.get());
        if let Some(target) = st.fetches.get(&fetch).copied()
            && st.tree.is_wanted(&target)
        {
            st.fetches.remove(&fetch);
            let events = st.tree.fetch_failed(fetch);
            self.tree_events(st, events, out);
        }
    }

    // ----- tree, votes, commits -------------------------------------------

    /// Turns block-tree events into protocol steps, in the transition table's
    /// order: fetches, H1, T1 (`high_qc`), C1 for newly certified blocks,
    /// a deferred proposal, then V1 for each newly valid proposal.
    fn tree_events(&self, st: &mut ConsensusState, events: TreeEvents, out: &mut Vec<Effect>) {
        let TreeEvents {
            inserted,
            proposals,
            fetches,
            certified,
            high_qc_raised,
            conflict,
            rejected: _,
        } = events;
        for fetch in fetches {
            st.fetches.insert(fetch.id, fetch.block_id);
            out.push(Effect::FetchAncestors {
                fetch: fetch.id,
                block_id: fetch.block_id,
                max: self.validator.limits().max_sync_blocks,
            });
        }
        st.fetches.retain(|_, block| st.tree.is_wanted(block));
        if let Some(evidence) = conflict {
            self.halt(st, evidence, out);
        }
        if high_qc_raised {
            let high_qc = st.tree.high_qc().clone();
            let leaders = self.view_leaders(&st.tree);
            let actions = st.pacemaker.on_qc(&high_qc, &self.env(&leaders));
            self.pacemaker_actions(st, actions, out);
        }
        for id in certified {
            self.commit_check(st, &id, out);
        }
        // D-102: votes that arrived before their block.
        for id in &inserted {
            if let Some(round) = st.tree.get(id).map(ValidatedBlock::round) {
                self.try_form_qc(st, round, id, out);
            }
        }
        if !inserted.is_empty() {
            self.lead_on_track(st, out);
            self.try_build_proposal(st, out);
        }
        for proposal in proposals {
            self.on_valid_proposal(st, &proposal, out);
        }
    }

    /// D-102: the block certified by `QC_{v-1}` arrived after this node
    /// entered `v`, and shows that this node leads `v` on track.
    fn lead_on_track(&self, st: &mut ConsensusState, out: &mut Vec<Effect>) {
        let view = st.pacemaker.current_view();
        if st.pacemaker.entry_tc().is_some() || st.pacemaker.proposed() || st.proposing.is_some() {
            return;
        }
        let leaders = self.view_leaders(&st.tree);
        if leaders.leader_for(view, Entry::Qc) != Some(st.self_id) {
            return;
        }
        let actions = st.pacemaker.lead_on_track(view);
        self.pacemaker_actions(st, actions, out);
    }

    /// V1 after validation: T2 on the entry TC, then V2.
    fn on_valid_proposal(
        &self,
        st: &mut ConsensusState,
        proposal: &ValidatedProposal,
        out: &mut Vec<Effect>,
    ) {
        if let Some(tc) = proposal.entry_tc() {
            let leaders = self.view_leaders(&st.tree);
            let actions = st.pacemaker.on_tc(tc, &self.env(&leaders));
            self.pacemaker_actions(st, actions, out);
        }
        let block = proposal.block();
        st.proposal_seen = st.proposal_seen.max(block.round());
        if st.closed.is_some() {
            return; // D-151 B2: the epoch is over for this node.
        }
        // D-138: no vote for a block whose time is too far ahead of this
        // node's clock. It stays in the tree: a quorum may still certify it.
        if let Some(timestamp) = block.timestamp()
            && timestamp.get() > st.clock.get().saturating_add(MAX_CLOCK_AHEAD.get())
        {
            if st.clock_refusals.len() == LOCK_REFUSALS_KEPT {
                st.clock_refusals.remove(0);
            }
            st.clock_refusals.push(block.round());
            return;
        }
        match st.safety.authorize_vote(block, st.pacemaker.current_view()) {
            Ok(intent) => persist(st, &intent, Purpose::Vote, out),
            Err(Refusal::ConflictingCertificates(evidence)) => self.halt(st, *evidence, out),
            Err(Refusal::BelowLock { .. }) => {
                if st.lock_refusals.len() == LOCK_REFUSALS_KEPT {
                    st.lock_refusals.remove(0);
                }
                st.lock_refusals.push(block.round());
            }
            Err(_) => {}
        }
    }

    /// C1 on a certified, stored block `B'`: if its justify is from the
    /// previous view, its parent `B` and every uncommitted ancestor are final.
    fn commit_check(&self, st: &mut ConsensusState, child: &BlockId, out: &mut Vec<Effect>) {
        let Some(child_block) = st.tree.get(child) else {
            return;
        };
        let VerifiedParent::Quorum(tip_qc) = child_block.justify().clone() else {
            return;
        };
        if tip_qc.view().checked_next() != Some(child_block.round()) {
            return;
        }
        let Some(child_qc) = st.tree.certificate(child).cloned() else {
            return;
        };
        let child_block = child_block.clone();
        let tip = tip_qc.block_id();
        let finalized = st.finality_tip;
        if st.tree.is_ancestor(&tip, &finalized.id) == Some(true) {
            return; // Already final: duplicate finality is ignored.
        }
        if st.tree.is_ancestor(&finalized.id, &tip) != Some(true) {
            if let Some(evidence) = Self::commit_conflict(st, &tip) {
                self.halt(st, evidence, out);
            }
            return;
        }
        let Ok(path) = st.tree.commit_path(&tip) else {
            return;
        };
        let mut blocks: Vec<ValidatedBlock> = path
            .iter()
            .filter_map(|id| st.tree.get(id))
            .filter(|b| b.height() > finalized.height)
            .cloned()
            .collect();
        // D-151 B1: the epoch finalizes nothing above its boundary; a commit
        // of a suffix block finalizes its ancestors up to the boundary, and
        // the suffix blocks become the proof's bridge (D-168).
        let boundary = self.validator.boundary();
        let bridge = match boundary {
            Some(boundary) => {
                let at = blocks.partition_point(|b| b.height() <= boundary);
                blocks.split_off(at)
            }
            None => Vec::new(),
        };
        let Some(last) = blocks.last() else {
            return; // The boundary block is already final.
        };
        let last = last.id();
        let Some(tip_ref) = st.tree.parent_ref(&last) else {
            return;
        };
        let commit = st.next_commit;
        st.next_commit = commit.checked_next().unwrap_or(commit);
        st.finality_tip = tip_ref;
        st.finality.insert(commit, (last, blocks.clone()));
        if boundary == Some(tip_ref.height) {
            self.close(st, tip_ref, &child_qc, out);
        }
        out.push(Effect::PersistFinality {
            commit,
            record: FinalityRecord {
                blocks,
                tip_qc,
                child: Box::new(child_block),
                child_qc,
                bridge,
            },
        });
    }

    /// D-151 B2: the closing block is final; stop acting in this epoch.
    /// D-178: first send the QC that committed it, once, in a `NewView` to
    /// this epoch's validators: the one who formed it would otherwise be
    /// the only one to know, and the rest would wait for a timeout. Those
    /// that miss it still catch up by range sync once they see the next
    /// epoch's messages (D-169).
    fn close(
        &self,
        st: &mut ConsensusState,
        closing: ParentRef,
        child_qc: &VerifiedQc,
        out: &mut Vec<Effect>,
    ) {
        if let Some(next) = child_qc.view().checked_next() {
            out.push(Effect::Broadcast(ConsensusMsg::NewView(NewView {
                view: next,
                high_qc: ParentCertificate::Quorum(child_qc.qc().clone()),
            })));
        }
        st.closed = Some(closing);
        st.proposing = None;
        let actions = st.pacemaker.halt();
        self.pacemaker_actions(st, actions, out);
    }

    /// Evidence that committing `tip` would replace finalized history.
    fn commit_conflict(st: &ConsensusState, tip: &BlockId) -> Option<HaltEvidence> {
        let finalized = st.finality_tip;
        let tip_height = st.tree.parent_ref(tip)?.height;
        if tip_height <= finalized.height {
            let committed = st.tree.ancestor_at(&finalized.id, tip_height)?;
            HaltEvidence::conflicting_commit(tip_height, committed, *tip)
        } else {
            let ancestor = st.tree.ancestor_at(tip, finalized.height)?;
            HaltEvidence::conflicting_commit(finalized.height, finalized.id, ancestor)
        }
    }

    fn on_finality(&self, st: &mut ConsensusState, commit: CommitId, out: &mut Vec<Effect>) {
        // Batches are persisted in order; anything else is stale or a duplicate.
        if st.finality.keys().next() != Some(&commit) {
            return;
        }
        let Some((tip, blocks)) = st.finality.remove(&commit) else {
            return;
        };
        if st.tree.mark_committed(&tip).is_err() {
            return;
        }
        let last = blocks.last().map(ValidatedBlock::as_parent);
        out.push(Effect::ApplyCommitted { commit, blocks });
        if let Some(closing) = st.closed
            && last == Some(closing)
        {
            out.push(Effect::EpochClosed { closing });
            return;
        }
        self.range_sync(st, out);
        // Keep a sync window of committed blocks, plus the lock and high_qc blocks.
        let committed = st.tree.committed().height;
        let retain = Height::new(
            committed
                .get()
                .saturating_sub(u64::from(self.validator.limits().max_sync_blocks)),
        );
        let keep = [
            st.safety.durable().locked_qc().block_id(),
            st.tree.high_qc().block_id(),
        ];
        st.tree.prune(retain, &keep);
    }

    // ----- pacemaker -----------------------------------------------------

    fn pacemaker_actions(
        &self,
        st: &mut ConsensusState,
        actions: Vec<Action>,
        out: &mut Vec<Effect>,
    ) {
        for action in actions {
            match action {
                Action::ArmTimer {
                    id, duration_ms, ..
                } => out.push(Effect::ArmTimer {
                    timer: id,
                    duration_ms,
                }),
                Action::CancelTimer(id) => out.push(Effect::CancelTimer(id)),
                Action::EnteredView { view, .. } => {
                    // D-98: the leader of v + 2 still collects votes for v.
                    st.votes
                        .reset_below(Round::new(view.get().saturating_sub(2)));
                    st.own_timeouts = st.own_timeouts.split_off(&view);
                    if st.proposing.as_ref().is_some_and(|p| p.view < view) {
                        st.proposing = None;
                    }
                }
                Action::SendNewView { view, leader } => out.push(Effect::Send {
                    to: leader,
                    msg: ConsensusMsg::NewView(NewView {
                        view,
                        high_qc: st.tree.high_qc().to_raw(),
                    }),
                }),
                Action::Propose { view, .. } => self.start_proposal(st, view, out),
                // D-102: the D-13 leader's proposal wins if it came in time.
                Action::ProposeAsBackup { view } if st.proposal_seen < view => {
                    self.start_proposal(st, view, out);
                }
                Action::SendTimeout { view } => {
                    if let Ok(intent) = st.safety.authorize_timeout(view) {
                        persist(st, &intent, Purpose::Timeout, out);
                    }
                }
                Action::RetransmitTimeout { view } => {
                    if let Some(timeout) = st.own_timeouts.get(&view) {
                        out.push(Effect::Broadcast(ConsensusMsg::Timeout(TimeoutMsg {
                            timeout: *timeout,
                            high_qc: st.tree.high_qc().to_raw(),
                        })));
                    }
                }
                Action::BroadcastTc(tc) => {
                    out.push(Effect::Broadcast(ConsensusMsg::TimeoutCertificate(
                        tc.tc().clone(),
                    )));
                }
                Action::ProposeAsBackup { .. } | Action::Stopped(_) => {}
            }
        }
    }

    // ----- proposing (P2) ------------------------------------------------

    fn start_proposal(&self, st: &mut ConsensusState, view: Round, out: &mut Vec<Effect>) {
        if st.halt.is_some() || st.closed.is_some() {
            return;
        }
        let request = st.next_request;
        st.next_request = request.checked_next().unwrap_or(request);
        let waiting = self.at_risk_votes(st, view);
        if !waiting.is_empty() {
            out.push(Effect::ArmTimer {
                timer: TimerId::new(GRACE_TIMER | view.get()),
                duration_ms: st.pacemaker.config().timing().timing().delta_ms,
            });
        }
        st.proposing = Some(Proposing {
            view,
            request,
            payload: None,
            waiting,
        });
        let limits = self.validator.limits();
        let parent = st.tree.high_qc().block_id();
        // D-151 B1: a suffix block is empty, so ask for nothing.
        let suffix = self.validator.boundary().is_some_and(|boundary| {
            st.tree
                .parent_ref(&parent)
                .is_some_and(|p| p.height >= boundary)
        });
        out.push(Effect::RequestBatch {
            request,
            parent,
            max_txs: if suffix { 0 } else { limits.max_block_txs },
            max_bytes: if suffix { 0 } else { limits.max_payload_bytes },
        });
    }

    /// D-103: on track, the validators whose vote for `view - 1` this
    /// leader lacks although they voted the previous time it collected a QC
    /// (a crashed validator did not, so no one waits for it), and who would
    /// not be active after the new block without it (inactive already, or
    /// at the edge of the window). Empty unless this node collected a quorum
    /// for the `high_qc` block itself.
    fn at_risk_votes(&self, st: &ConsensusState, view: Round) -> BTreeSet<usize> {
        let high_qc = st.tree.high_qc();
        if st.pacemaker.entry_tc().is_some() || high_qc.view().checked_next() != Some(view) {
            return BTreeSet::new();
        }
        let block = high_qc.block_id();
        let Some(meta) = st.tree.chain_meta(&block) else {
            return BTreeSet::new();
        };
        let set = self.validator.certs().set();
        let have = st.votes.voters(high_qc.view(), &block, set);
        let Some(have) = have else {
            return BTreeSet::new();
        };
        let next = Height::new(meta.height.get().saturating_add(1));
        let Some(&previous) = st.collected.iter().rev().find(|v| **v < high_qc.view()) else {
            return BTreeSet::new();
        };
        (0..set.len())
            .filter(|i| !have.contains(i))
            .filter(|i| st.heard.get(i).is_some_and(|v| *v >= previous))
            .filter(|&i| !meta.activity.active(i, next))
            .collect()
    }

    fn on_batch(
        &self,
        st: &mut ConsensusState,
        request: RequestId,
        payload: InlinePayload,
        out: &mut Vec<Effect>,
    ) {
        match &mut st.proposing {
            Some(p) if p.request == request && p.payload.is_none() => p.payload = Some(payload),
            _ => return,
        }
        self.try_build_proposal(st, out);
    }

    /// Builds the block once the payload is in and the `high_qc` block is
    /// known: parent = `high_qc` block, `justify = high_qc`, and `TC_{v-1}`
    /// attached exactly when `high_qc` is not from view `v - 1`.
    fn try_build_proposal(&self, st: &mut ConsensusState, out: &mut Vec<Effect>) {
        let Some(Proposing {
            view,
            payload: Some(payload),
            waiting,
            ..
        }) = st.proposing.clone()
        else {
            return;
        };
        if !waiting.is_empty() {
            return; // D-103: until the votes arrive or the grace timer fires.
        }
        if view != st.pacemaker.current_view() || st.halt.is_some() {
            st.proposing = None;
            return;
        }
        let high_qc = st.tree.high_qc().clone();
        let Some(parent) = st.tree.parent_ref(&high_qc.block_id()) else {
            return; // The tree is fetching the high_qc block; retry on insert.
        };
        // D-102: a leader that entered by TC leads by D-13 and always
        // attaches it; an on-track leader proposes on `QC_{v-1}` alone.
        let entry_tc = match st.pacemaker.entry_tc() {
            Some(tc) if tc.view().checked_next() == Some(view) => Some(tc.clone()),
            None if high_qc.view().checked_next() == Some(view) => None,
            _ => {
                st.proposing = None;
                return;
            }
        };
        // D-103: every vote this node collected for the parent goes into
        // the justify, not only the first quorum.
        let justify = match &high_qc {
            VerifiedParent::Quorum(qc) => {
                let set = self.validator.certs().set();
                st.votes
                    .all(qc.view(), &qc.block_id(), set)
                    .and_then(|votes| self.validator.certs().assemble_qc(&votes).ok())
                    .filter(|full| full.power() > qc.power())
                    .map_or_else(
                        || high_qc.to_raw(),
                        |full| ParentCertificate::Quorum(full.qc().clone()),
                    )
            }
            VerifiedParent::Genesis { .. } | VerifiedParent::EpochStart { .. } => high_qc.to_raw(),
        };
        st.proposing = None;
        let Some(height) = parent.height.checked_next() else {
            return;
        };
        // D-151 B1: blocks above the epoch's boundary are empty.
        let payload = match self.validator.boundary() {
            Some(boundary) if height > boundary => Payload::default()
                .validate(self.validator.limits())
                .unwrap_or(payload),
            _ => payload,
        };
        let certs = self.validator.certs();
        // D-138: the proposer's clock, kept above the parent's timestamp.
        let timestamp = certs.context().is_v2().then(|| {
            st.clock
                .max(Millis::new(parent.timestamp.get().saturating_add(1)))
        });
        let block = Block {
            header: BlockHeader {
                parent_id: parent.id,
                height,
                round: view,
                epoch: certs.set().epoch(),
                timestamp,
                proposer: st.self_id,
                payload_hash: payload.payload().hash(self.validator.hasher()),
                justify,
            },
            payload: payload.into_payload(),
        };
        let Ok(block) = self.validator.validate_block(block, &parent) else {
            return;
        };
        if let Ok(intent) = st.safety.authorize_proposal(&block) {
            persist(
                st,
                &intent,
                Purpose::Proposal {
                    block: Box::new(block),
                    entry_tc,
                },
                out,
            );
        }
    }

    // ----- signing path --------------------------------------------------

    fn on_persisted(
        st: &mut ConsensusState,
        intent: IntentId,
        sequence: JournalSequence,
        out: &mut Vec<Effect>,
    ) {
        match st.safety.persisted(intent, sequence) {
            Ok(Some(durable)) => out.push(Effect::SignAuthorized(durable)),
            Ok(None) => {
                st.intents.remove(&intent);
            }
            Err(_) if st.safety.is_failed() => st.intents.clear(),
            Err(_) => {}
        }
    }

    fn on_signature(
        &self,
        st: &mut ConsensusState,
        intent: IntentId,
        signature: SignatureBytes,
        out: &mut Vec<Effect>,
    ) {
        let certs = self.validator.certs();
        match st.safety.signed(intent, signature, certs.verifier()) {
            Ok(signed) => {
                if let Some(purpose) = st.intents.remove(&intent) {
                    self.release(st, purpose, &signed, out);
                }
            }
            Err(_) if st.safety.is_failed() => st.intents.clear(),
            Err(_) => {
                if st.halt.is_some() {
                    st.intents.remove(&intent);
                }
            }
        }
    }

    /// Sends a released signature where its kind goes, applying this node's
    /// own copy first.
    fn release(
        &self,
        st: &mut ConsensusState,
        purpose: Purpose,
        signed: &Signed,
        out: &mut Vec<Effect>,
    ) {
        let certs = self.validator.certs();
        match purpose {
            Purpose::Vote => {
                let Some(vote) = signed.vote() else { return };
                for leader in self.vote_targets(st, vote.view, &vote.block_id) {
                    if leader == st.self_id {
                        if let Ok(vote) = certs.verify_vote(&vote) {
                            self.collect_vote(st, vote, out);
                        }
                    } else {
                        out.push(Effect::Send {
                            to: leader,
                            msg: ConsensusMsg::Vote(vote),
                        });
                    }
                }
            }
            Purpose::Timeout => {
                let Some(timeout) = signed.timeout() else {
                    return;
                };
                st.own_timeouts.insert(timeout.view, timeout);
                out.push(Effect::Broadcast(ConsensusMsg::Timeout(TimeoutMsg {
                    timeout,
                    high_qc: st.tree.high_qc().to_raw(),
                })));
                if let Ok(verified) = certs.verify_timeout(&timeout) {
                    let leaders = self.view_leaders(&st.tree);
                    let actions = st.pacemaker.on_timeout(&verified, &self.env(&leaders));
                    self.pacemaker_actions(st, actions, out);
                }
            }
            Purpose::Proposal { block, entry_tc } => {
                let Some((_, signature)) = signed.proposal() else {
                    return;
                };
                let proposal = Proposal {
                    block: block.to_block(),
                    entry_tc: entry_tc.map(|tc| tc.tc().clone()),
                    signature,
                };
                out.push(Effect::Broadcast(ConsensusMsg::Proposal(Box::new(
                    proposal.clone(),
                ))));
                let events = st
                    .tree
                    .receive_proposal(proposal, &self.rule(), &self.validator);
                self.tree_events(st, events, out);
            }
            Purpose::Halt | Purpose::Discard => {}
        }
    }

    /// H1: record evidence, persist the halt, stop the pacemaker. Committed
    /// history and sync answers continue.
    fn halt(&self, st: &mut ConsensusState, evidence: HaltEvidence, out: &mut Vec<Effect>) {
        if st.halt.is_some() {
            return;
        }
        st.halt = Some(evidence.clone());
        st.proposing = None;
        out.push(Effect::Halted(evidence.clone()));
        if let Ok(intent) = st.safety.halt(evidence) {
            persist(st, &intent, Purpose::Halt, out);
        }
        let actions = st.pacemaker.halt();
        self.pacemaker_actions(st, actions, out);
    }
}

fn persist(
    st: &mut ConsensusState,
    intent: &SafetyIntent,
    purpose: Purpose,
    out: &mut Vec<Effect>,
) {
    st.intents.insert(intent.id(), purpose);
    out.push(Effect::PersistSafety {
        intent: intent.id(),
        record: intent.record().clone(),
    });
}

/// The pacemaker's view of the schedule (D-102): D-13, except that a view
/// entered with `QC_{v-1}` is led by the on-track leader after the block
/// that QC certifies, once that block is known.
pub(crate) struct ViewLeaders<'a, L> {
    schedule: &'a L,
    set: &'a sagittarius_types::ValidatorSet,
    tree: &'a BlockTree,
}

impl<L: LeaderSchedule> LeaderSchedule for ViewLeaders<'_, L> {
    fn leader(&self, view: Round) -> ValidatorId {
        self.schedule.leader(view)
    }

    fn leader_among(&self, view: Round, eligible: &[bool]) -> Option<ValidatorId> {
        self.schedule.leader_among(view, eligible)
    }

    fn backup(&self, view: Round) -> Option<ValidatorId> {
        Some(crate::reputation::backup_leader(
            self.schedule,
            self.set,
            view,
        ))
    }

    fn leader_for(&self, view: Round, entry: Entry) -> Option<ValidatorId> {
        if entry == Entry::Tc {
            return Some(self.schedule.leader(view));
        }
        let previous = Round::new(view.get().checked_sub(1)?);
        let high_qc = self.tree.high_qc();
        let certified = if high_qc.view() == previous {
            high_qc.block_id()
        } else {
            self.tree.qc_for_view(previous)?.block_id()
        };
        let meta: ChainMeta = self.tree.chain_meta(&certified)?;
        Some(on_track_leader(self.schedule, self.set, view, &meta))
    }
}
