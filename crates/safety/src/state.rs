//! Safety state, what an intent authorizes, halt evidence, and the journal
//! record that persists them.

use std::fmt;

use sagittarius_types::{
    BlockId, Decode, DecodeError, DecodeLimits, Domain, Encode, EpochNumber, Height,
    ParentCertificate, ProposalStatement, ProtocolContext, QuorumCertificate, Reader, Round,
    Statement, TimeoutStatement, VerifiedParent, VerifiedQc, VoteStatement, decode_exact,
};

/// What one safety intent lets the node sign: the exact statement, whose
/// canonical encoding is the signable byte string. `Nothing` is a record that
/// only changes state (the halt record).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Authorization {
    Nothing,
    Vote(VoteStatement),
    Timeout(TimeoutStatement),
    Proposal(ProposalStatement),
}

impl Authorization {
    /// The signing domain, or `None` for a state-only record.
    pub fn domain(&self) -> Option<Domain> {
        match self {
            Self::Nothing => None,
            Self::Vote(_) => Some(VoteStatement::DOMAIN),
            Self::Timeout(_) => Some(TimeoutStatement::DOMAIN),
            Self::Proposal(_) => Some(ProposalStatement::DOMAIN),
        }
    }

    /// The exact bytes the signer signs (in [`Authorization::domain`]).
    pub fn statement_bytes(&self) -> Option<Vec<u8>> {
        match self {
            Self::Nothing => None,
            Self::Vote(s) => Some(s.to_canonical_bytes()),
            Self::Timeout(s) => Some(s.to_canonical_bytes()),
            Self::Proposal(s) => Some(s.to_canonical_bytes()),
        }
    }

    pub(crate) fn context_and_epoch(&self) -> Option<(ProtocolContext, EpochNumber)> {
        match self {
            Self::Nothing => None,
            Self::Vote(s) => Some((s.context, s.epoch)),
            Self::Timeout(s) => Some((s.context, s.epoch)),
            Self::Proposal(s) => Some((s.context, s.epoch)),
        }
    }
}

impl Encode for Authorization {
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Self::Nothing => out.push(0),
            Self::Vote(s) => {
                out.push(1);
                s.encode(out);
            }
            Self::Timeout(s) => {
                out.push(2);
                s.encode(out);
            }
            Self::Proposal(s) => {
                out.push(3);
                s.encode(out);
            }
        }
    }
}

impl Decode for Authorization {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        match u8::decode(reader)? {
            0 => Ok(Self::Nothing),
            1 => Ok(Self::Vote(VoteStatement {
                context: ProtocolContext::decode(reader)?,
                epoch: EpochNumber::decode(reader)?,
                view: Round::decode(reader)?,
                block_id: BlockId::decode(reader)?,
            })),
            2 => Ok(Self::Timeout(TimeoutStatement {
                context: ProtocolContext::decode(reader)?,
                epoch: EpochNumber::decode(reader)?,
                view: Round::decode(reader)?,
            })),
            3 => Ok(Self::Proposal(ProposalStatement {
                context: ProtocolContext::decode(reader)?,
                epoch: EpochNumber::decode(reader)?,
                round: Round::decode(reader)?,
                block_id: BlockId::decode(reader)?,
            })),
            tag => Err(DecodeError::InvalidTag {
                type_name: "Authorization",
                tag,
            }),
        }
    }
}

/// Why a node stopped voting, proposing, and timing out (H1, D-23).
///
/// Built only through constructors that check the conflict is real, so a
/// duplicate delivery of one certificate is never evidence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HaltEvidence(Evidence);

#[derive(Clone, Debug, PartialEq, Eq)]
enum Evidence {
    /// Two certificates for one `(epoch, view)` and different blocks, ordered
    /// by block ID so the evidence has one encoding.
    ConflictingQcs(QuorumCertificate, QuorumCertificate),
    /// A block was to be committed at `height`, where `committed` already is.
    ConflictingCommit {
        height: Height,
        committed: BlockId,
        conflicting: BlockId,
    },
}

impl HaltEvidence {
    /// Two valid QCs from one context, epoch, and view, for different blocks.
    /// `None` if they do not conflict.
    pub fn conflicting_qcs(a: &VerifiedQc, b: &VerifiedQc) -> Option<Self> {
        if a.context() != b.context()
            || a.epoch() != b.epoch()
            || a.view() != b.view()
            || a.block_id() == b.block_id()
        {
            return None;
        }
        let (first, second) = if a.block_id() < b.block_id() {
            (a, b)
        } else {
            (b, a)
        };
        Some(Self(Evidence::ConflictingQcs(
            first.qc().clone(),
            second.qc().clone(),
        )))
    }

    /// A commit of `conflicting` at `height` where `committed` is final.
    /// `None` if the two are the same block.
    pub fn conflicting_commit(
        height: Height,
        committed: BlockId,
        conflicting: BlockId,
    ) -> Option<Self> {
        (committed != conflicting).then_some(Self(Evidence::ConflictingCommit {
            height,
            committed,
            conflicting,
        }))
    }

    pub fn qcs(&self) -> Option<(&QuorumCertificate, &QuorumCertificate)> {
        match &self.0 {
            Evidence::ConflictingQcs(a, b) => Some((a, b)),
            Evidence::ConflictingCommit { .. } => None,
        }
    }

    /// `(height, committed, conflicting)` for a conflicting commit.
    pub fn commit(&self) -> Option<(Height, BlockId, BlockId)> {
        match &self.0 {
            Evidence::ConflictingCommit {
                height,
                committed,
                conflicting,
            } => Some((*height, *committed, *conflicting)),
            Evidence::ConflictingQcs(..) => None,
        }
    }
}

impl Encode for HaltEvidence {
    fn encode(&self, out: &mut Vec<u8>) {
        match &self.0 {
            Evidence::ConflictingQcs(a, b) => {
                out.push(0);
                a.encode(out);
                b.encode(out);
            }
            Evidence::ConflictingCommit {
                height,
                committed,
                conflicting,
            } => {
                out.push(1);
                height.encode(out);
                committed.encode(out);
                conflicting.encode(out);
            }
        }
    }
}

impl Decode for HaltEvidence {
    /// Structural checks only; recovery verifies the certificates' signatures.
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        match u8::decode(reader)? {
            0 => {
                let a = QuorumCertificate::decode(reader)?;
                let b = QuorumCertificate::decode(reader)?;
                if a.epoch != b.epoch || a.view != b.view || a.block_id >= b.block_id {
                    return Err(DecodeError::Invalid("certificates do not conflict"));
                }
                Ok(Self(Evidence::ConflictingQcs(a, b)))
            }
            1 => {
                let height = Height::decode(reader)?;
                let committed = BlockId::decode(reader)?;
                let conflicting = BlockId::decode(reader)?;
                Self::conflicting_commit(height, committed, conflicting)
                    .ok_or(DecodeError::Invalid("commit does not conflict"))
            }
            tag => Err(DecodeError::InvalidTag {
                type_name: "HaltEvidence",
                tag,
            }),
        }
    }
}

/// The durable safety state of one validator (protocol "Per-validator state").
///
/// `last_voted_view` only rises, `locked_qc` only moves to a certificate of a
/// higher view, `last_proposed_view` only rises, and `halt` is never cleared.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SafetyState {
    pub(crate) last_voted_view: Round,
    pub(crate) last_proposed_view: Round,
    pub(crate) locked_qc: VerifiedParent,
    pub(crate) halt: Option<HaltEvidence>,
}

impl SafetyState {
    /// The state before any vote: locked on the genesis certificate.
    /// The state at an epoch's start: nothing signed, locked on the epoch's
    /// root certificate (genesis, or the epoch start, D-166).
    pub(crate) fn at_root(root: VerifiedParent) -> Self {
        Self {
            last_voted_view: Round::ZERO,
            last_proposed_view: Round::ZERO,
            locked_qc: root,
            halt: None,
        }
    }

    /// Highest view in which the node voted or timed out.
    pub fn last_voted_view(&self) -> Round {
        self.last_voted_view
    }

    /// Highest round in which the node signed a proposal.
    pub fn last_proposed_view(&self) -> Round {
        self.last_proposed_view
    }

    /// Certificate of the last proposal the node voted for.
    pub fn locked_qc(&self) -> &VerifiedParent {
        &self.locked_qc
    }

    pub fn halt(&self) -> Option<&HaltEvidence> {
        self.halt.as_ref()
    }

    pub(crate) fn to_record(
        &self,
        epoch: EpochNumber,
        authorization: Authorization,
    ) -> SafetyRecord {
        SafetyRecord {
            epoch,
            last_voted_view: self.last_voted_view,
            last_proposed_view: self.last_proposed_view,
            locked_qc: self.locked_qc.to_raw(),
            halt: self.halt.clone(),
            authorization,
        }
    }
}

/// One safety journal record: a full snapshot of the safety state after an
/// intent, together with the exact statement that intent authorizes.
///
/// Snapshots make recovery independent of which appends survived a crash: the
/// last durable record is the state (D-36). Every field is untrusted after a
/// round trip through storage; recovery verifies the certificates again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SafetyRecord {
    /// The epoch whose safety state this is (D-167); each epoch starts
    /// fresh.
    pub epoch: EpochNumber,
    pub last_voted_view: Round,
    pub last_proposed_view: Round,
    pub locked_qc: ParentCertificate,
    pub halt: Option<HaltEvidence>,
    pub authorization: Authorization,
}

/// Format version of [`SafetyRecord`], the first byte of its encoding.
/// Version 1 adds the epoch after it (D-167); version 0 records, written
/// before epochs, are epoch 0.
pub const RECORD_VERSION: u8 = 1;

impl SafetyRecord {
    pub fn to_bytes(&self) -> Vec<u8> {
        self.to_canonical_bytes()
    }

    /// Decodes one record and rejects trailing bytes and unknown versions.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, DecodeError> {
        // Records hold no length-prefixed fields; certificates size their
        // signature lists from the bitmap, at most 128 entries.
        decode_exact(bytes, DecodeLimits::new(0, 0))
    }
}

impl Encode for SafetyRecord {
    fn encode(&self, out: &mut Vec<u8>) {
        out.push(RECORD_VERSION);
        self.epoch.encode(out);
        self.last_voted_view.encode(out);
        self.last_proposed_view.encode(out);
        self.locked_qc.encode(out);
        self.halt.encode(out);
        self.authorization.encode(out);
    }
}

impl Decode for SafetyRecord {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let epoch = match u8::decode(reader)? {
            0 => EpochNumber::ZERO,
            RECORD_VERSION => EpochNumber::decode(reader)?,
            version => {
                return Err(DecodeError::InvalidTag {
                    type_name: "SafetyRecord version",
                    tag: version,
                });
            }
        };
        Ok(Self {
            epoch,
            last_voted_view: Round::decode(reader)?,
            last_proposed_view: Round::decode(reader)?,
            locked_qc: ParentCertificate::decode(reader)?,
            halt: Option::<HaltEvidence>::decode(reader)?,
            authorization: Authorization::decode(reader)?,
        })
    }
}

impl fmt::Display for Authorization {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Nothing => write!(f, "state only"),
            Self::Vote(s) => write!(f, "vote for {} in view {}", s.block_id, s.view),
            Self::Timeout(s) => write!(f, "timeout for view {}", s.view),
            Self::Proposal(s) => write!(f, "proposal of {} in round {}", s.block_id, s.round),
        }
    }
}
