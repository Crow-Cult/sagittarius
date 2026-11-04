//! The consensus reducer (E2.4): `transition(state, input) -> (state, effects)`.
//!
//! It wires the logical pacemaker, the safety rules, and the block tree to
//! the transition table in `docs/protocol.md`. Every input is processed to
//! completion and returns its effects in the order the runtime must carry them
//! out. The reducer reads no clock, performs no I/O, and draws no randomness;
//! signature verification is deterministic and happens here, signing never
//! does (it is the `SignAuthorized` effect).

use std::collections::BTreeMap;

use sagittarius_pacemaker::{Action, Env, LeaderSchedule, Pacemaker, PacemakerConfig};
use sagittarius_safety::{
    Authorization, DurableIntent, HaltEvidence, Recovered, Refusal, SafetyIntent, SafetyRecord,
    SafetyRules, Signed,
};
use sagittarius_types::{
    Block, BlockHeader, BlockId, BlockValidator, CommitId, CommitProof, ConsensusMsg, Encode,
    ExecutionResult, FetchId, Hasher, Height, InlinePayload, IntentId, JournalSequence, NewView,
    ParentCertificate, ParentRef, Proposal, QuorumCertificate, RequestId, Round, SignatureBytes,
    SyncKind, SyncRequest, SyncResponse, Timeout, TimeoutMsg, TimerId, Timing, TimingError,
    ValidatedBlock, ValidatedProposal, ValidatorId, VerifiedParent, VerifiedQc, VerifiedTc,
    VerifiedVote, Verifier,
};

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
    Message {
        from: ValidatorId,
        msg: ConsensusMsg,
    },
    TimerExpired(TimerId),
    /// The payload asked for by `RequestBatch`.
    BatchReady(RequestId, InlinePayload),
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
    /// Ask the mempool for a payload; it comes back as `BatchReady`.
    RequestBatch {
        request: RequestId,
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
    Halted(HaltEvidence),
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
}

impl FinalityRecord {
    /// The proof storage keeps with the batch (D-65).
    pub fn proof(&self) -> CommitProof {
        CommitProof {
            tip_qc: self.tip_qc.clone(),
            child: (*self.child).clone(),
            child_qc: self.child_qc.clone(),
        }
    }
}

/// Lock refusals kept for inspection (the most recent ones).
const LOCK_REFUSALS_KEPT: usize = 64;

/// Range fetch IDs have the top bit set, so they never collide with the
/// tree's ancestor fetch IDs.
const RANGE_FETCH: u64 = 1 << 63;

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
    /// Finality batches handed to storage, in order.
    finality: BTreeMap<CommitId, (BlockId, Vec<ValidatedBlock>)>,
    /// The tip of the last batch handed to storage (or the committed tip).
    finality_tip: ParentRef,
    next_commit: CommitId,
    next_request: RequestId,
    /// The last execution result reported.
    applied: Option<ExecutionResult>,
    halt: Option<HaltEvidence>,
    started: bool,
    /// Rounds of valid proposals this node refused because their justify
    /// was below its lock. After GST an honest leader's proposal must never
    /// be among them: that is what the leader wait (and D-69) guarantee.
    lock_refusals: Vec<Round>,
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
        let Recovered { rules, resume } = recovered;
        let self_id = rules.config().self_id();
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
            tree: BlockTree::rooted_at(genesis_id, committed, limits),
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
            finality: BTreeMap::new(),
            finality_tip: committed,
            next_commit: CommitId::new(1),
            next_request: RequestId::new(1),
            applied: None,
            halt: None,
            started: false,
            lock_refusals: Vec::new(),
        })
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

    /// Buffered votes, for resource checks.
    pub fn buffered_votes(&self) -> usize {
        self.votes.len()
    }
}

/// The reducer's fixed collaborators for one epoch: block and certificate
/// validation, and the leader schedule. Shared by every node in a simulation.
pub struct Engine<'a, H, V, L> {
    validator: &'a BlockValidator<'a, H, V>,
    leaders: &'a L,
}

impl<'a, H: Hasher, V: Verifier, L: LeaderSchedule> Engine<'a, H, V, L> {
    pub fn new(validator: &'a BlockValidator<'a, H, V>, leaders: &'a L) -> Self {
        Self { validator, leaders }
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
            Input::Message { from, msg } => self.on_message(st, from, msg, &mut out),
            Input::TimerExpired(timer) => {
                let actions = st.pacemaker.on_timer(timer);
                self.pacemaker_actions(st, actions, &mut out);
            }
            Input::BatchReady(request, payload) => self.on_batch(st, request, payload, &mut out),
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

    fn env(&self) -> Env<'_, L, V> {
        Env {
            leaders: self.leaders,
            certs: self.validator.certs(),
        }
    }

    fn leader(&self, view: Round) -> ValidatorId {
        self.leaders.leader(view)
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
        let high_qc = st.tree.high_qc().clone();
        let actions = st.pacemaker.start(&high_qc, &self.env());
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
            // D-87: transaction gossip is the runtime's mempool's business.
            ConsensusMsg::Transactions(_) => {}
            ConsensusMsg::Proposal(proposal) => {
                if proposal.block.header.height > st.range_target {
                    st.range_target = proposal.block.header.height;
                    self.range_sync(st, out);
                }
                let leader = self.leader(proposal.block.header.round);
                let events = st.tree.receive_proposal(*proposal, leader, self.validator);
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
                    let actions = st.pacemaker.on_timeout(&timeout, &self.env());
                    self.pacemaker_actions(st, actions, out);
                }
            }
            ConsensusMsg::TimeoutCertificate(tc) => {
                if let Ok(tc) = certs.verify_tc(&tc) {
                    let actions = st.pacemaker.on_tc(&tc, &self.env());
                    self.pacemaker_actions(st, actions, out);
                }
            }
            // N1: only the view's leader uses a NewView.
            ConsensusMsg::NewView(new_view) => {
                if self.leader(new_view.view) == st.self_id
                    && let Ok(verified) = certs.verify_new_view(&new_view)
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

    /// Q1: collect votes for a view this node leads next; form the QC at
    /// quorum power and run T1 on it.
    fn collect_vote(&self, st: &mut ConsensusState, vote: VerifiedVote, out: &mut Vec<Effect>) {
        let view = vote.view();
        let current = st.pacemaker.current_view();
        let Some(next) = view.checked_next() else {
            return;
        };
        if self.leader(next) != st.self_id
            || view < current
            || view.get() > current.get().saturating_add(VOTE_WINDOW)
        {
            return;
        }
        let certs = self.validator.certs();
        if let Some(votes) = st.votes.add(vote, certs.set())
            && let Ok(qc) = certs.assemble_qc(&votes)
        {
            let events = st.tree.observe_qc(&qc);
            self.tree_events(st, events, out);
        }
    }

    /// D-67: while the newest proposal seen is more than half a sync window
    /// above the finality tip, keep one committed-range fetch in flight.
    fn range_sync(&self, st: &mut ConsensusState, out: &mut Vec<Effect>) {
        let max = self.validator.limits().max_sync_blocks;
        let tip = st.finality_tip.height;
        if st.range.is_some()
            || st.halt.is_some()
            || st.range_target <= st.range_paused
            || st.range_target.get() <= tip.get().saturating_add(u64::from(max / 2))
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
            let events = st.tree.receive_committed(response.blocks, self.validator);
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
            }),
        });
    }

    fn on_sync_response(
        &self,
        st: &mut ConsensusState,
        response: SyncResponse,
        out: &mut Vec<Effect>,
    ) {
        let events = st.tree.receive_fetched(response.blocks, self.validator);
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
            let actions = st.pacemaker.on_qc(&high_qc, &self.env());
            self.pacemaker_actions(st, actions, out);
        }
        for id in certified {
            self.commit_check(st, &id, out);
        }
        if !inserted.is_empty() {
            self.try_build_proposal(st, out);
        }
        for proposal in proposals {
            self.on_valid_proposal(st, &proposal, out);
        }
    }

    /// V1 after validation: T2 on the entry TC, then V2.
    fn on_valid_proposal(
        &self,
        st: &mut ConsensusState,
        proposal: &ValidatedProposal,
        out: &mut Vec<Effect>,
    ) {
        if let Some(tc) = proposal.entry_tc() {
            let actions = st.pacemaker.on_tc(tc, &self.env());
            self.pacemaker_actions(st, actions, out);
        }
        let block = proposal.block();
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
        let blocks: Vec<ValidatedBlock> = path
            .iter()
            .filter_map(|id| st.tree.get(id))
            .filter(|b| b.height() > finalized.height)
            .cloned()
            .collect();
        let Some(tip_ref) = st.tree.parent_ref(&tip) else {
            return;
        };
        let commit = st.next_commit;
        st.next_commit = commit.checked_next().unwrap_or(commit);
        st.finality_tip = tip_ref;
        st.finality.insert(commit, (tip, blocks.clone()));
        out.push(Effect::PersistFinality {
            commit,
            record: FinalityRecord {
                blocks,
                tip_qc,
                child: Box::new(child_block),
                child_qc,
            },
        });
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
        out.push(Effect::ApplyCommitted { commit, blocks });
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
                    st.votes.reset_below(view);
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
                Action::Stopped(_) => {}
            }
        }
    }

    // ----- proposing (P2) ------------------------------------------------

    fn start_proposal(&self, st: &mut ConsensusState, view: Round, out: &mut Vec<Effect>) {
        if st.halt.is_some() {
            return;
        }
        let request = st.next_request;
        st.next_request = request.checked_next().unwrap_or(request);
        st.proposing = Some(Proposing {
            view,
            request,
            payload: None,
        });
        let limits = self.validator.limits();
        out.push(Effect::RequestBatch {
            request,
            max_txs: limits.max_block_txs,
            max_bytes: limits.max_payload_bytes,
        });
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
            ..
        }) = st.proposing.clone()
        else {
            return;
        };
        if view != st.pacemaker.current_view() || st.halt.is_some() {
            st.proposing = None;
            return;
        }
        let high_qc = st.tree.high_qc().clone();
        let Some(parent) = st.tree.parent_ref(&high_qc.block_id()) else {
            return; // The tree is fetching the high_qc block; retry on insert.
        };
        let entry_tc = if high_qc.view().checked_next() == Some(view) {
            None
        } else {
            match st.pacemaker.entry_tc() {
                Some(tc) if tc.view().checked_next() == Some(view) => Some(tc.clone()),
                _ => {
                    st.proposing = None;
                    return;
                }
            }
        };
        st.proposing = None;
        let Some(height) = parent.height.checked_next() else {
            return;
        };
        let certs = self.validator.certs();
        let block = Block {
            header: BlockHeader {
                parent_id: parent.id,
                height,
                round: view,
                epoch: certs.set().epoch(),
                proposer: st.self_id,
                payload_hash: payload.payload().hash(self.validator.hasher()),
                justify: high_qc.to_raw(),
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
                let Some(next) = vote.view.checked_next() else {
                    return;
                };
                let leader = self.leader(next);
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
                    let actions = st.pacemaker.on_timeout(&verified, &self.env());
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
                    .receive_proposal(proposal, st.self_id, self.validator);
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
