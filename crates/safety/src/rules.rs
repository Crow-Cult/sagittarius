//! Vote, proposal, and timeout authorization (V2, P2, O1), the durable
//! intent handshake, recovery, and halting (H1).
//!
//! Every signature follows one path (architecture, "Deterministic event and
//! effect boundary"):
//!
//! 1. `authorize_*` checks the rule against the *reserved* state, which
//!    includes every intent still in flight, and returns a [`SafetyIntent`]
//!    holding the exact statement and the next state. The reservation is
//!    immediate, so a second, conflicting request is refused even while the
//!    first is not yet durable.
//! 2. The runtime appends [`SafetyIntent::record`] to the safety journal.
//! 3. [`SafetyRules::persisted`] accepts the matching acknowledgment and only
//!    then returns a [`DurableIntent`], the one value a signer is given.
//! 4. [`SafetyRules::signed`] accepts the matching signature and only then
//!    returns a [`Signed`] statement that may be sent.
//!
//! A journal write failure stops all signing until restart (fail-stop).

use std::collections::BTreeMap;
use std::fmt;

use sagittarius_types::{
    CertError, CertVerifier, Domain, EpochNumber, IntentId, JournalSequence, ProposalStatement,
    ProtocolContext, PublicKeyBytes, Round, SignatureBytes, Signer, Timeout, TimeoutStatement,
    ValidatedBlock, ValidatorId, ValidatorSet, VerifiedParent, Verifier, Vote, VoteStatement,
};

use crate::state::{Authorization, HaltEvidence, SafetyRecord, SafetyState};

/// Intents that may be in flight at once (reserved but not yet signed or
/// dropped). A vote, a timeout, and a proposal in one view need three; the
/// rest absorbs a slow journal. A halt is always accepted.
pub const MAX_PENDING: usize = 8;

/// The node's identity in one epoch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SafetyConfig {
    context: ProtocolContext,
    epoch: EpochNumber,
    self_id: ValidatorId,
    public_key: PublicKeyBytes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotAMember(pub ValidatorId);

impl fmt::Display for NotAMember {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "validator {} is not in the set", self.0)
    }
}

impl std::error::Error for NotAMember {}

impl SafetyConfig {
    pub fn new(
        context: ProtocolContext,
        set: &ValidatorSet,
        self_id: ValidatorId,
    ) -> Result<Self, NotAMember> {
        let index = set.index_of(&self_id).ok_or(NotAMember(self_id))?;
        Ok(Self {
            context,
            epoch: set.epoch(),
            self_id,
            public_key: *set.validators()[index].public_key(),
        })
    }

    pub fn context(&self) -> &ProtocolContext {
        &self.context
    }

    pub fn epoch(&self) -> EpochNumber {
        self.epoch
    }

    pub fn self_id(&self) -> ValidatorId {
        self.self_id
    }
}

/// A reserved authorization, to be appended to the journal. Not signable.
#[derive(Debug, PartialEq, Eq)]
pub struct SafetyIntent {
    id: IntentId,
    record: SafetyRecord,
}

impl SafetyIntent {
    pub fn id(&self) -> IntentId {
        self.id
    }

    /// The journal record: the next safety state and the exact statement.
    pub fn record(&self) -> &SafetyRecord {
        &self.record
    }

    pub fn authorization(&self) -> &Authorization {
        &self.record.authorization
    }
}

/// An authorization the journal has acknowledged as durable: the only input a
/// signer accepts. Constructed only by [`SafetyRules::persisted`] and
/// [`SafetyRules::recover`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DurableIntent {
    id: IntentId,
    sequence: JournalSequence,
    authorization: Authorization,
    domain: Domain,
    bytes: Vec<u8>,
}

impl DurableIntent {
    fn new(id: IntentId, sequence: JournalSequence, authorization: Authorization) -> Option<Self> {
        Some(Self {
            id,
            sequence,
            authorization,
            domain: authorization.domain()?,
            bytes: authorization.statement_bytes()?,
        })
    }

    pub fn id(&self) -> IntentId {
        self.id
    }

    /// Journal position of the record that made this intent durable.
    pub fn sequence(&self) -> JournalSequence {
        self.sequence
    }

    pub fn authorization(&self) -> &Authorization {
        &self.authorization
    }

    pub fn domain(&self) -> Domain {
        self.domain
    }

    /// The exact bytes to sign.
    pub fn statement_bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Signs the durable statement. The runtime calls this (or an external
    /// signer with the same domain and bytes) for `SignAuthorized`.
    pub fn sign_with(&self, signer: &impl Signer) -> SignatureBytes {
        signer.sign(self.domain, &self.bytes)
    }
}

/// A signed statement released for sending.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signed {
    id: IntentId,
    authorization: Authorization,
    signature: SignatureBytes,
    signer: ValidatorId,
}

impl Signed {
    pub fn id(&self) -> IntentId {
        self.id
    }

    pub fn authorization(&self) -> &Authorization {
        &self.authorization
    }

    pub fn signature(&self) -> &SignatureBytes {
        &self.signature
    }

    /// The `Vote` message, if this was a vote.
    pub fn vote(&self) -> Option<Vote> {
        match self.authorization {
            Authorization::Vote(s) => Some(Vote {
                epoch: s.epoch,
                view: s.view,
                block_id: s.block_id,
                voter: self.signer,
                signature: self.signature,
            }),
            _ => None,
        }
    }

    /// The `Timeout` message, if this was a timeout.
    pub fn timeout(&self) -> Option<Timeout> {
        match self.authorization {
            Authorization::Timeout(s) => Some(Timeout {
                epoch: s.epoch,
                view: s.view,
                sender: self.signer,
                signature: self.signature,
            }),
            _ => None,
        }
    }

    /// The proposal statement and its signature, if this was a proposal.
    pub fn proposal(&self) -> Option<(ProposalStatement, SignatureBytes)> {
        match self.authorization {
            Authorization::Proposal(s) => Some((s, self.signature)),
            _ => None,
        }
    }
}

/// Why an authorization was refused. No refusal changes any state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// H1 is in effect.
    Halted,
    /// A journal failure stopped signing; restart and recover.
    Failed,
    /// [`MAX_PENDING`] intents are already in flight.
    Busy,
    WrongEpoch {
        expected: EpochNumber,
        found: EpochNumber,
    },
    /// The block's certificate was verified under another context.
    WrongContext,
    ZeroView,
    /// V2: votes are cast only in the current view.
    NotCurrentView {
        view: Round,
        current: Round,
    },
    /// V2: `v > last_voted_view`, which also covers a timeout already signed
    /// for the view.
    AlreadyVoted {
        view: Round,
        last_voted: Round,
    },
    /// V2: `justify.view >= locked_qc.view`.
    BelowLock {
        justify: Round,
        locked: Round,
    },
    /// The proposal's certificate and the lock certify different blocks in the
    /// same view. The evidence is for [`SafetyRules::halt`].
    ConflictingCertificates(Box<HaltEvidence>),
    /// P2: only the round's proposer signs its proposal.
    NotProposer,
    /// P2: `v > last_proposed_view`.
    AlreadyProposed {
        round: Round,
        last_proposed: Round,
    },
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Halted => write!(f, "halted"),
            Self::Failed => write!(f, "signing stopped after a journal failure"),
            Self::Busy => write!(f, "too many intents in flight"),
            Self::WrongEpoch { expected, found } => write!(f, "epoch {found}, expected {expected}"),
            Self::WrongContext => write!(f, "certificate from another protocol context"),
            Self::ZeroView => write!(f, "view 0 is not a live view"),
            Self::NotCurrentView { view, current } => {
                write!(f, "vote for view {view} while in view {current}")
            }
            Self::AlreadyVoted { view, last_voted } => {
                write!(f, "view {view} is not above last voted view {last_voted}")
            }
            Self::BelowLock { justify, locked } => {
                write!(
                    f,
                    "justify view {justify} is below the lock at view {locked}"
                )
            }
            Self::ConflictingCertificates(_) => {
                write!(f, "justify and lock certify different blocks in one view")
            }
            Self::NotProposer => write!(f, "block proposer is not this validator"),
            Self::AlreadyProposed {
                round,
                last_proposed,
            } => write!(
                f,
                "round {round} is not above last proposed round {last_proposed}"
            ),
        }
    }
}

impl std::error::Error for Refusal {}

/// A journal acknowledgment or signature that does not match an intent.
/// Unless noted, the completion is ignored and nothing changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompletionError {
    /// No intent with this ID is in flight (stale, duplicate, or invented).
    Unknown(IntentId),
    /// The intent is already durable; this is a duplicate acknowledgment.
    AlreadyPersisted(IntentId),
    /// A signature for an intent that is not yet durable.
    NotPersisted(IntentId),
    /// Acknowledged before an older intent: the journal reordered writes.
    /// Signing stops.
    OutOfOrder {
        expected: IntentId,
        found: IntentId,
    },
    /// Journal sequence did not increase. Signing stops.
    SequenceNotIncreasing {
        last: JournalSequence,
        found: JournalSequence,
    },
    /// The signature does not verify under the node's key for the durable
    /// statement. The intent stays durable and may be signed again.
    BadSignature(IntentId),
    Halted,
    Failed,
}

impl fmt::Display for CompletionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown(id) => write!(f, "no intent {id} in flight"),
            Self::AlreadyPersisted(id) => write!(f, "intent {id} is already durable"),
            Self::NotPersisted(id) => write!(f, "intent {id} is not durable yet"),
            Self::OutOfOrder { expected, found } => {
                write!(f, "intent {found} acknowledged before {expected}")
            }
            Self::SequenceNotIncreasing { last, found } => {
                write!(f, "journal sequence {found} after {last}")
            }
            Self::BadSignature(id) => write!(f, "bad signature for intent {id}"),
            Self::Halted => write!(f, "halted"),
            Self::Failed => write!(f, "signing stopped after a journal failure"),
        }
    }
}

impl std::error::Error for CompletionError {}

/// The journal could not be turned back into a safety state. The node must
/// not sign until an operator resolves it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecoveryError {
    /// The verifier is for another context or epoch than the config.
    VerifierMismatch,
    SequenceNotIncreasing {
        previous: JournalSequence,
        found: JournalSequence,
    },
    /// A record moves a monotonic field backwards or clears the halt flag:
    /// an acknowledged record was lost or rewritten.
    Regression(JournalSequence),
    /// A statement in the record is for another context or epoch.
    ForeignStatement(JournalSequence),
    /// A record's statement is not covered by the state in the same record.
    Inconsistent(JournalSequence),
    /// A certificate in the record does not verify.
    Certificate(JournalSequence, CertError),
    /// A record from a later epoch than the one recovered: the journal is
    /// ahead of the executed chain (D-167).
    FutureEpoch(JournalSequence),
    /// The node halted in an earlier epoch and was never cleared: a halt
    /// carries over epochs until an operator acts (D-23, D-167).
    HaltedInEarlierEpoch(EpochNumber),
}

impl fmt::Display for RecoveryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::VerifierMismatch => write!(f, "verifier context or epoch differs from config"),
            Self::SequenceNotIncreasing { previous, found } => {
                write!(f, "journal sequence {found} after {previous}")
            }
            Self::Regression(s) => write!(f, "record {s} regresses the safety state"),
            Self::ForeignStatement(s) => write!(f, "record {s} holds a foreign statement"),
            Self::Inconsistent(s) => write!(f, "record {s} authorizes beyond its own state"),
            Self::Certificate(s, e) => write!(f, "record {s}: {e}"),
            Self::FutureEpoch(s) => write!(f, "record {s} is from a later epoch"),
            Self::HaltedInEarlierEpoch(e) => write!(f, "halted in epoch {e}"),
        }
    }
}

impl std::error::Error for RecoveryError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    AwaitingPersist,
    AwaitingSignature,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Pending {
    authorization: Authorization,
    next: SafetyState,
    phase: Phase,
    /// Set once durable, for intents that are signable.
    durable: Option<DurableIntent>,
}

/// Safety rules for one validator in one epoch. Deterministic and free of I/O.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SafetyRules {
    config: SafetyConfig,
    /// State as of the last acknowledged record.
    durable: SafetyState,
    last_sequence: Option<JournalSequence>,
    /// `durable` plus every intent in flight; authorization checks use this.
    reserved: SafetyState,
    /// In flight, keyed by ID, which is issue order.
    pending: BTreeMap<IntentId, Pending>,
    /// `None` once every ID is used; issuing then stops signing.
    next_intent: Option<IntentId>,
    failed: bool,
}

/// Result of [`SafetyRules::recover`].
#[derive(Debug)]
pub struct Recovered {
    pub rules: SafetyRules,
    /// The statement of the last durable record, to sign and send again: the
    /// crash may have come before its signature left the node. Signing it
    /// again is safe because the journal already authorizes exactly it.
    pub resume: Option<DurableIntent>,
}

impl SafetyRules {
    /// Rebuilds the safety state from every durable journal record (an empty
    /// journal gives the genesis state).
    ///
    /// Checks that sequences increase, that no record moves the state
    /// backwards, that each statement belongs to this context and epoch and is
    /// covered by its own record's state, and verifies every certificate again.
    pub fn recover<V: Verifier>(
        config: SafetyConfig,
        certs: &CertVerifier<V>,
        records: &[(JournalSequence, SafetyRecord)],
    ) -> Result<Recovered, RecoveryError> {
        if *certs.context() != config.context || certs.set().epoch() != config.epoch {
            return Err(RecoveryError::VerifierMismatch);
        }
        let mut state = SafetyState::at_root(certs.root_certificate());
        let mut last: Option<(JournalSequence, Authorization)> = None;
        // D-167: records of earlier epochs only order the journal; the
        // latest of them may hold a halt, which carries over.
        let mut latest: Option<JournalSequence> = None;
        let mut earlier_halt = None;
        for (sequence, record) in records {
            let sequence = *sequence;
            if let Some(previous) = latest
                && sequence <= previous
            {
                return Err(RecoveryError::SequenceNotIncreasing {
                    previous,
                    found: sequence,
                });
            }
            latest = Some(sequence);
            if record.epoch < config.epoch {
                earlier_halt = record.halt.is_some().then_some(record.epoch);
                continue;
            }
            if record.epoch > config.epoch {
                return Err(RecoveryError::FutureEpoch(sequence));
            }
            if let Some(epoch) = earlier_halt.filter(|_| last.is_none()) {
                return Err(RecoveryError::HaltedInEarlierEpoch(epoch));
            }
            let next = Self::verify_record(&config, certs, sequence, record)?;
            if next.last_voted_view < state.last_voted_view
                || next.last_proposed_view < state.last_proposed_view
                || next.locked_qc.view() < state.locked_qc.view()
                || (state.halt.is_some() && next.halt.is_none())
            {
                return Err(RecoveryError::Regression(sequence));
            }
            state = next;
            last = Some((sequence, record.authorization));
        }
        if last.is_none()
            && let Some(epoch) = earlier_halt
        {
            return Err(RecoveryError::HaltedInEarlierEpoch(epoch));
        }
        let next_intent = IntentId::new(latest.map_or(0, JournalSequence::get)).checked_next();
        let mut rules = Self {
            config,
            durable: state.clone(),
            last_sequence: latest,
            reserved: state,
            pending: BTreeMap::new(),
            next_intent,
            failed: false,
        };
        let resume = match last {
            Some((sequence, authorization)) if rules.durable.halt.is_none() => {
                rules.resume(sequence, authorization)
            }
            _ => None,
        };
        Ok(Recovered { rules, resume })
    }

    fn verify_record<V: Verifier>(
        config: &SafetyConfig,
        certs: &CertVerifier<V>,
        sequence: JournalSequence,
        record: &SafetyRecord,
    ) -> Result<SafetyState, RecoveryError> {
        let locked_qc = certs
            .verify_certificate(&record.locked_qc)
            .map_err(|e| RecoveryError::Certificate(sequence, e))?;
        if let Some((a, b)) = record.halt.as_ref().and_then(HaltEvidence::qcs) {
            for qc in [a, b] {
                certs
                    .verify_qc(qc)
                    .map_err(|e| RecoveryError::Certificate(sequence, e))?;
            }
        }
        if let Some((context, epoch)) = record.authorization.context_and_epoch()
            && (context != config.context || epoch != config.epoch)
        {
            return Err(RecoveryError::ForeignStatement(sequence));
        }
        let covered = match record.authorization {
            Authorization::Nothing => true,
            Authorization::Vote(s) => {
                s.view != Round::ZERO
                    && s.view <= record.last_voted_view
                    && record.locked_qc.view() < s.view
            }
            Authorization::Timeout(s) => s.view != Round::ZERO && s.view <= record.last_voted_view,
            Authorization::Proposal(s) => {
                s.round != Round::ZERO && s.round <= record.last_proposed_view
            }
        };
        if !covered {
            return Err(RecoveryError::Inconsistent(sequence));
        }
        Ok(SafetyState {
            last_voted_view: record.last_voted_view,
            last_proposed_view: record.last_proposed_view,
            locked_qc,
            halt: record.halt.clone(),
        })
    }

    /// Re-issues the last durable statement as a signable intent.
    fn resume(
        &mut self,
        sequence: JournalSequence,
        authorization: Authorization,
    ) -> Option<DurableIntent> {
        let id = self.take_intent_id()?;
        let durable = DurableIntent::new(id, sequence, authorization)?;
        self.pending.insert(
            id,
            Pending {
                authorization,
                next: self.durable.clone(),
                phase: Phase::AwaitingSignature,
                durable: Some(durable.clone()),
            },
        );
        Some(durable)
    }

    pub fn config(&self) -> &SafetyConfig {
        &self.config
    }

    /// State as of the last journal acknowledgment.
    pub fn durable(&self) -> &SafetyState {
        &self.durable
    }

    /// State including every intent in flight.
    pub fn reserved(&self) -> &SafetyState {
        &self.reserved
    }

    pub fn is_halted(&self) -> bool {
        self.reserved.halt.is_some()
    }

    /// True after a journal failure; only a restart and recovery clear it.
    pub fn is_failed(&self) -> bool {
        self.failed
    }

    pub fn pending(&self) -> usize {
        self.pending.len()
    }

    /// V2: vote for `block`, proposed in the current view.
    ///
    /// The block, and so its `justify`, must have been validated under this
    /// node's context. On success the reserved state has
    /// `last_voted_view = v` and `locked_qc = justify` (when it ranks higher).
    pub fn authorize_vote(
        &mut self,
        block: &ValidatedBlock,
        current_view: Round,
    ) -> Result<SafetyIntent, Refusal> {
        self.check_open()?;
        self.check_epoch(block.header().epoch)?;
        let view = block.round();
        if view != current_view {
            return Err(Refusal::NotCurrentView {
                view,
                current: current_view,
            });
        }
        if view <= self.reserved.last_voted_view {
            return Err(Refusal::AlreadyVoted {
                view,
                last_voted: self.reserved.last_voted_view,
            });
        }
        let justify = block.justify();
        if let VerifiedParent::Quorum(qc) = justify
            && *qc.context() != self.config.context
        {
            return Err(Refusal::WrongContext);
        }
        let locked = &self.reserved.locked_qc;
        if justify.view() < locked.view() {
            return Err(Refusal::BelowLock {
                justify: justify.view(),
                locked: locked.view(),
            });
        }
        if justify.view() == locked.view() && justify.block_id() != locked.block_id() {
            if let (VerifiedParent::Quorum(a), VerifiedParent::Quorum(b)) = (justify, locked)
                && let Some(evidence) = HaltEvidence::conflicting_qcs(a, b)
            {
                return Err(Refusal::ConflictingCertificates(Box::new(evidence)));
            }
            return Err(Refusal::WrongContext);
        }
        let mut next = self.reserved.clone();
        next.last_voted_view = view;
        if justify.view() > locked.view() {
            next.locked_qc = justify.clone();
        }
        let authorization = Authorization::Vote(VoteStatement {
            context: self.config.context,
            epoch: self.config.epoch,
            view,
            block_id: block.id(),
        });
        self.issue(authorization, next)
    }

    /// O1 / O2: time out `view`; `last_voted_view := max(last_voted_view, view)`,
    /// so the node never votes in a view it timed out.
    pub fn authorize_timeout(&mut self, view: Round) -> Result<SafetyIntent, Refusal> {
        self.check_open()?;
        if view == Round::ZERO {
            return Err(Refusal::ZeroView);
        }
        let mut next = self.reserved.clone();
        next.last_voted_view = next.last_voted_view.max(view);
        let authorization = Authorization::Timeout(TimeoutStatement {
            context: self.config.context,
            epoch: self.config.epoch,
            view,
        });
        self.issue(authorization, next)
    }

    /// P2: sign the proposal of `block`, which this node built for its round.
    /// At most one proposal per round, so a leader cannot equivocate even
    /// across restarts.
    pub fn authorize_proposal(&mut self, block: &ValidatedBlock) -> Result<SafetyIntent, Refusal> {
        self.check_open()?;
        self.check_epoch(block.header().epoch)?;
        if block.header().proposer != self.config.self_id {
            return Err(Refusal::NotProposer);
        }
        let round = block.round();
        if round <= self.reserved.last_proposed_view {
            return Err(Refusal::AlreadyProposed {
                round,
                last_proposed: self.reserved.last_proposed_view,
            });
        }
        let mut next = self.reserved.clone();
        next.last_proposed_view = round;
        let authorization = Authorization::Proposal(ProposalStatement {
            context: self.config.context,
            epoch: self.config.epoch,
            round,
            block_id: block.id(),
        });
        self.issue(authorization, next)
    }

    /// H1: stop voting, proposing, and timing out, and persist the flag with
    /// its evidence in one record. Takes effect at once: later authorizations
    /// are refused and no further signature is released, including for
    /// intents already in flight.
    pub fn halt(&mut self, evidence: HaltEvidence) -> Result<SafetyIntent, Refusal> {
        if self.failed {
            return Err(Refusal::Failed);
        }
        if self.reserved.halt.is_some() {
            return Err(Refusal::Halted);
        }
        let mut next = self.reserved.clone();
        next.halt = Some(evidence);
        self.issue(Authorization::Nothing, next)
    }

    /// The journal acknowledged intent `id` as durable at `sequence`.
    ///
    /// Acknowledgments must arrive in issue order with increasing sequence
    /// numbers; anything else means the journal cannot be trusted, and signing
    /// stops. Returns the intent to sign, or `None` for a state-only record or
    /// while halted.
    pub fn persisted(
        &mut self,
        id: IntentId,
        sequence: JournalSequence,
    ) -> Result<Option<DurableIntent>, CompletionError> {
        if self.failed {
            return Err(CompletionError::Failed);
        }
        let oldest = self
            .pending
            .iter()
            .find(|(_, p)| p.phase == Phase::AwaitingPersist)
            .map(|(&id, _)| id);
        match self.pending.get(&id) {
            None => return Err(CompletionError::Unknown(id)),
            Some(p) if p.phase == Phase::AwaitingSignature => {
                return Err(CompletionError::AlreadyPersisted(id));
            }
            Some(_) => {}
        }
        if oldest != Some(id) {
            self.fail();
            return Err(CompletionError::OutOfOrder {
                expected: oldest.unwrap_or(id),
                found: id,
            });
        }
        if let Some(last) = self.last_sequence
            && sequence <= last
        {
            self.fail();
            return Err(CompletionError::SequenceNotIncreasing {
                last,
                found: sequence,
            });
        }
        self.last_sequence = Some(sequence);
        let Some(pending) = self.pending.get_mut(&id) else {
            return Err(CompletionError::Unknown(id));
        };
        self.durable = pending.next.clone();
        let signable = if self.reserved.halt.is_none() {
            DurableIntent::new(id, sequence, pending.authorization)
        } else {
            None
        };
        if let Some(durable) = signable {
            pending.phase = Phase::AwaitingSignature;
            pending.durable = Some(durable.clone());
            Ok(Some(durable))
        } else {
            self.pending.remove(&id);
            Ok(None)
        }
    }

    /// The journal append for intent `id` failed. Its record may or may not be
    /// durable, so nothing can be signed safely until recovery reads the
    /// journal again: signing stops (fail-stop).
    pub fn persist_failed(&mut self, id: IntentId) -> Result<(), CompletionError> {
        if self.failed {
            return Err(CompletionError::Failed);
        }
        if !self.pending.contains_key(&id) {
            return Err(CompletionError::Unknown(id));
        }
        self.fail();
        Ok(())
    }

    /// The signer returned `signature` for durable intent `id`. Released only
    /// if it verifies under this node's key for exactly the durable statement.
    pub fn signed(
        &mut self,
        id: IntentId,
        signature: SignatureBytes,
        verifier: &impl Verifier,
    ) -> Result<Signed, CompletionError> {
        if self.failed {
            return Err(CompletionError::Failed);
        }
        if self.reserved.halt.is_some() {
            self.pending.remove(&id);
            return Err(CompletionError::Halted);
        }
        let durable = match self.pending.get(&id) {
            None => return Err(CompletionError::Unknown(id)),
            Some(Pending {
                durable: Some(durable),
                phase: Phase::AwaitingSignature,
                ..
            }) => durable,
            Some(_) => return Err(CompletionError::NotPersisted(id)),
        };
        verifier
            .verify(
                &self.config.public_key,
                durable.domain,
                &durable.bytes,
                &signature,
            )
            .map_err(|_| CompletionError::BadSignature(id))?;
        let authorization = durable.authorization;
        self.pending.remove(&id);
        Ok(Signed {
            id,
            authorization,
            signature,
            signer: self.config.self_id,
        })
    }

    fn check_open(&self) -> Result<(), Refusal> {
        if self.failed {
            return Err(Refusal::Failed);
        }
        if self.reserved.halt.is_some() {
            return Err(Refusal::Halted);
        }
        if self.pending.len() >= MAX_PENDING {
            return Err(Refusal::Busy);
        }
        Ok(())
    }

    fn check_epoch(&self, epoch: EpochNumber) -> Result<(), Refusal> {
        if epoch == self.config.epoch {
            Ok(())
        } else {
            Err(Refusal::WrongEpoch {
                expected: self.config.epoch,
                found: epoch,
            })
        }
    }

    fn issue(
        &mut self,
        authorization: Authorization,
        next: SafetyState,
    ) -> Result<SafetyIntent, Refusal> {
        let Some(id) = self.take_intent_id() else {
            self.fail();
            return Err(Refusal::Failed);
        };
        let record = next.to_record(self.config.epoch, authorization);
        self.reserved = next.clone();
        self.pending.insert(
            id,
            Pending {
                authorization,
                next,
                phase: Phase::AwaitingPersist,
                durable: None,
            },
        );
        Ok(SafetyIntent { id, record })
    }

    /// IDs continue from the last durable journal sequence, so they do not
    /// repeat a durable record's ID across restarts.
    fn take_intent_id(&mut self) -> Option<IntentId> {
        let id = self.next_intent?;
        self.next_intent = id.checked_next();
        Some(id)
    }

    fn fail(&mut self) {
        self.failed = true;
        self.pending.clear();
    }
}
