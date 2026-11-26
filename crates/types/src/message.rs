//! Consensus wire messages and their validation.

use std::fmt;

use crate::block::{Block, BlockError, BlockHeader, BlockValidator, ParentRef, ValidatedBlock};
use crate::cert::{
    CertError, CertVerifier, ParentCertificate, QuorumCertificate, Timeout, TimeoutCertificate,
    VerifiedParent, VerifiedTc, Vote,
};
use crate::codec::{Decode, DecodeError, Encode, Reader};
use crate::context::ProtocolContext;
use crate::params::{DecodeWith, Wire, bounded_len};
use crate::payload::Payload;
use crate::primitives::{
    BlockId, EpochNumber, Height, RequestId, Round, SignatureBytes, ValidatorId,
};
use crate::scheme::{Hasher, Signer, Verifier};
use crate::statement::{ProposalStatement, Statement};

/// `header ‖ payload ‖ entry_tc ‖ signature`. The signature covers the
/// [`ProposalStatement`] for the block ID; the entry TC authenticates itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proposal {
    pub block: Block,
    /// Present exactly when `justify` is not from view `round - 1`.
    pub entry_tc: Option<TimeoutCertificate>,
    pub signature: SignatureBytes,
}

impl Proposal {
    pub fn sign(
        block: Block,
        entry_tc: Option<TimeoutCertificate>,
        signer: &impl Signer,
        hasher: &impl Hasher,
        context: &ProtocolContext,
    ) -> Self {
        let signature = statement(&block.header, hasher, context).sign_with(signer);
        Self {
            block,
            entry_tc,
            signature,
        }
    }
}

fn statement(
    header: &BlockHeader,
    hasher: &impl Hasher,
    context: &ProtocolContext,
) -> ProposalStatement {
    ProposalStatement {
        context: *context,
        epoch: header.epoch,
        round: header.round,
        block_id: header.id(hasher, context),
    }
}

impl Encode for Proposal {
    fn encode(&self, out: &mut Vec<u8>) {
        self.block.encode(out);
        self.entry_tc.encode(out);
        self.signature.encode(out);
    }
}

impl DecodeWith for Proposal {
    fn decode_with(reader: &mut Reader<'_>, wire: &Wire) -> Result<Self, DecodeError> {
        Ok(Self {
            block: Block::decode_with(reader, wire)?,
            entry_tc: Option::decode(reader)?,
            signature: SignatureBytes::decode(reader)?,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProposalError {
    WrongLeader {
        expected: ValidatorId,
        found: ValidatorId,
    },
    BadSignature,
    Block(BlockError),
    /// `justify` is not from view `round - 1` and no entry TC was attached.
    MissingEntryEvidence,
    WrongEntryTc {
        expected: Round,
        found: Round,
    },
    EntryTc(CertError),
}

impl fmt::Display for ProposalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongLeader { expected, found } => {
                write!(f, "proposer {found} is not the leader {expected}")
            }
            Self::BadSignature => write!(f, "bad proposer signature"),
            Self::Block(e) => e.fmt(f),
            Self::MissingEntryEvidence => write!(f, "missing entry timeout certificate"),
            Self::WrongEntryTc { expected, found } => {
                write!(
                    f,
                    "entry timeout certificate for view {found}, expected {expected}"
                )
            }
            Self::EntryTc(e) => write!(f, "entry timeout certificate: {e}"),
        }
    }
}

impl std::error::Error for ProposalError {}

/// A proposal whose header is signed by the expected leader. Nothing else is
/// checked; the parent may still be unknown. Constructed only by
/// [`BlockValidator::verify_proposal_signature`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedProposal {
    proposal: Proposal,
    block_id: BlockId,
    leader: ValidatorId,
}

impl SignedProposal {
    pub fn proposal(&self) -> &Proposal {
        &self.proposal
    }

    pub fn block_id(&self) -> BlockId {
        self.block_id
    }

    pub fn leader(&self) -> ValidatorId {
        self.leader
    }

    pub fn into_proposal(self) -> Proposal {
        self.proposal
    }
}

/// A proposal from the expected leader, correctly signed, carrying a valid
/// block and exactly the entry evidence its round requires.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidatedProposal {
    block: ValidatedBlock,
    entry_tc: Option<VerifiedTc>,
    signature: SignatureBytes,
}

impl ValidatedProposal {
    pub fn block(&self) -> &ValidatedBlock {
        &self.block
    }

    pub fn entry_tc(&self) -> Option<&VerifiedTc> {
        self.entry_tc.as_ref()
    }

    pub fn signature(&self) -> &SignatureBytes {
        &self.signature
    }

    pub fn into_block(self) -> ValidatedBlock {
        self.block
    }

    pub fn to_proposal(&self) -> Proposal {
        Proposal {
            block: self.block.to_block(),
            entry_tc: self.entry_tc.as_ref().map(|tc| tc.tc().clone()),
            signature: self.signature,
        }
    }
}

impl<H: Hasher, V: Verifier> BlockValidator<H, V> {
    /// Checks only that `leader(round)` signed this header, which needs no
    /// parent. Lets a node buffer a proposal whose parent it has not seen yet
    /// without buffering unsigned data; [`Self::validate_signed_proposal`]
    /// runs the remaining checks once the parent is known.
    pub fn verify_proposal_signature(
        &self,
        proposal: Proposal,
        expected_leader: ValidatorId,
    ) -> Result<SignedProposal, ProposalError> {
        self.verify_proposal_signer(proposal, Some(expected_leader))
    }

    /// As [`Self::verify_proposal_signature`], with the leader check left to
    /// the caller when `expected_leader` is `None`: an on-track proposal's
    /// leader depends on its parent's chain (D-102), which may not be known
    /// yet. The proposer must still be a validator and must have signed.
    pub fn verify_proposal_signer(
        &self,
        proposal: Proposal,
        expected_leader: Option<ValidatorId>,
    ) -> Result<SignedProposal, ProposalError> {
        let header = &proposal.block.header;
        if let Some(expected) = expected_leader
            && header.proposer != expected
        {
            return Err(ProposalError::WrongLeader {
                expected,
                found: header.proposer,
            });
        }
        let set = self.certs().set();
        let index = set.index_of(&header.proposer).ok_or(ProposalError::Block(
            BlockError::UnknownProposer(header.proposer),
        ))?;
        let statement = statement(header, self.hasher(), self.certs().context());
        statement
            .verify_with(
                self.certs().verifier(),
                set.validators()[index].public_key(),
                &proposal.signature,
            )
            .map_err(|_| ProposalError::BadSignature)?;
        let leader = proposal.block.header.proposer;
        Ok(SignedProposal {
            proposal,
            block_id: statement.block_id,
            leader,
        })
    }

    /// `expected_leader` is `leader(round)`, computed by the caller.
    pub fn validate_proposal(
        &self,
        proposal: Proposal,
        parent: &ParentRef,
        expected_leader: ValidatorId,
    ) -> Result<ValidatedProposal, ProposalError> {
        let signed = self.verify_proposal_signature(proposal, expected_leader)?;
        self.validate_signed_proposal(signed, parent)
    }

    /// Completes [`Self::validate_proposal`] for a proposal whose signature
    /// was already checked: the block against `parent`, and the entry evidence.
    pub fn validate_signed_proposal(
        &self,
        signed: SignedProposal,
        parent: &ParentRef,
    ) -> Result<ValidatedProposal, ProposalError> {
        let Proposal {
            block,
            entry_tc,
            signature,
        } = signed.proposal;

        let block = self
            .validate_block(block, parent)
            .map_err(ProposalError::Block)?;
        let round = block.round();
        // D-102: a proposal on `QC_{v-1}` may still carry `TC_{v-1}`: its
        // proposer entered by the TC and leads by the D-13 schedule.
        let on_track = block.justify().view().checked_next() == Some(round);
        let entry_tc = if on_track && entry_tc.is_none() {
            None
        } else {
            let tc = entry_tc.ok_or(ProposalError::MissingEntryEvidence)?;
            // `round > justify.view >= 0`, so `round >= 1`.
            let expected = Round::new(round.get() - 1);
            if tc.view != expected {
                return Err(ProposalError::WrongEntryTc {
                    expected,
                    found: tc.view,
                });
            }
            Some(
                self.certs()
                    .verify_tc(&tc)
                    .map_err(ProposalError::EntryTc)?,
            )
        };
        Ok(ValidatedProposal {
            block,
            entry_tc,
            signature,
        })
    }
}

/// `timeout ‖ high_qc`: a signed timeout plus the sender's highest QC
/// (D-69). The signature covers only the timeout statement, so timeout
/// certificates aggregate as before; the QC authenticates itself, and
/// receivers run T1 on it, which pulls lagging nodes forward even when the
/// message that carried that QC was lost before GST.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimeoutMsg {
    pub timeout: Timeout,
    pub high_qc: ParentCertificate,
}

impl Encode for TimeoutMsg {
    fn encode(&self, out: &mut Vec<u8>) {
        self.timeout.encode(out);
        self.high_qc.encode(out);
    }
}

impl DecodeWith for TimeoutMsg {
    fn decode_with(reader: &mut Reader<'_>, wire: &Wire) -> Result<Self, DecodeError> {
        Ok(Self {
            timeout: Timeout::decode(reader)?,
            high_qc: ParentCertificate::decode_with(reader, wire)?,
        })
    }
}

/// `view ‖ high_qc`: sent to `leader(view)` on entering `view`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewView {
    pub view: Round,
    pub high_qc: ParentCertificate,
}

impl Encode for NewView {
    fn encode(&self, out: &mut Vec<u8>) {
        self.view.encode(out);
        self.high_qc.encode(out);
    }
}

impl DecodeWith for NewView {
    fn decode_with(reader: &mut Reader<'_>, wire: &Wire) -> Result<Self, DecodeError> {
        Ok(Self {
            view: Round::decode(reader)?,
            high_qc: ParentCertificate::decode_with(reader, wire)?,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NewViewError {
    /// The certificate must be from a view below the one being entered.
    CertificateNotBelowView {
        view: Round,
        qc_view: Round,
    },
    Cert(CertError),
}

impl fmt::Display for NewViewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CertificateNotBelowView { view, qc_view } => {
                write!(f, "high_qc view {qc_view} is not below view {view}")
            }
            Self::Cert(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for NewViewError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedNewView {
    view: Round,
    high_qc: VerifiedParent,
}

impl VerifiedNewView {
    pub fn view(&self) -> Round {
        self.view
    }

    pub fn high_qc(&self) -> &VerifiedParent {
        &self.high_qc
    }
}

impl<V: Verifier> CertVerifier<V> {
    pub fn verify_new_view(&self, new_view: &NewView) -> Result<VerifiedNewView, NewViewError> {
        let qc_view = new_view.high_qc.view();
        if qc_view >= new_view.view {
            return Err(NewViewError::CertificateNotBelowView {
                view: new_view.view,
                qc_view,
            });
        }
        let high_qc = self
            .verify_certificate(&new_view.high_qc)
            .map_err(NewViewError::Cert)?;
        Ok(VerifiedNewView {
            view: new_view.view,
            high_qc,
        })
    }
}

/// What a sync request asks for (decision D-29). `max` is in
/// `1..=max_sync_blocks`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncKind {
    /// `block_id` and up to `max - 1` of its ancestors, newest first.
    Ancestors { block_id: BlockId, max: u32 },
    /// Up to `max` committed blocks in ascending height from `from_height`.
    Committed { from_height: Height, max: u32 },
}

impl SyncKind {
    pub fn max(&self) -> u32 {
        match self {
            Self::Ancestors { max, .. } | Self::Committed { max, .. } => *max,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SyncRequest {
    pub request_id: RequestId,
    pub kind: SyncKind,
}

impl Encode for SyncRequest {
    fn encode(&self, out: &mut Vec<u8>) {
        self.request_id.encode(out);
        match &self.kind {
            SyncKind::Ancestors { block_id, max } => {
                out.push(0);
                block_id.encode(out);
                max.encode(out);
            }
            SyncKind::Committed { from_height, max } => {
                out.push(1);
                from_height.encode(out);
                max.encode(out);
            }
        }
    }
}

impl DecodeWith for SyncRequest {
    fn decode_with(reader: &mut Reader<'_>, wire: &Wire) -> Result<Self, DecodeError> {
        let limits = wire.limits();
        let request_id = RequestId::decode(reader)?;
        let kind = match u8::decode(reader)? {
            0 => SyncKind::Ancestors {
                block_id: BlockId::decode(reader)?,
                max: u32::decode(reader)?,
            },
            1 => SyncKind::Committed {
                from_height: Height::decode(reader)?,
                max: u32::decode(reader)?,
            },
            tag => {
                return Err(DecodeError::InvalidTag {
                    type_name: "SyncKind",
                    tag,
                });
            }
        };
        let max = kind.max();
        if max == 0 {
            return Err(DecodeError::Invalid("sync request for zero blocks"));
        }
        if max > limits.max_sync_blocks {
            return Err(DecodeError::LengthLimit {
                len: max,
                max: limits.max_sync_blocks,
            });
        }
        Ok(Self { request_id, kind })
    }
}

/// `request_id ‖ blocks ‖ tip_qc [‖ certificates]`. Every block is
/// untrusted and validated like any other; `tip_qc` certifies the last
/// block. From version 2, a committed range may end with the state
/// certificates its server stores at certified heights of the range, in
/// height order (D-177); the field is absent exactly when there are none,
/// so empty has one encoding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncResponse {
    pub request_id: RequestId,
    pub blocks: Vec<Block>,
    pub tip_qc: Option<QuorumCertificate>,
    pub certificates: Vec<crate::state_cert::StateCertificate>,
}

impl Encode for SyncResponse {
    fn encode(&self, out: &mut Vec<u8>) {
        self.request_id.encode(out);
        self.blocks.encode(out);
        self.tip_qc.encode(out);
        if !self.certificates.is_empty() {
            self.certificates.encode(out);
        }
    }
}

impl DecodeWith for SyncResponse {
    fn decode_with(reader: &mut Reader<'_>, wire: &Wire) -> Result<Self, DecodeError> {
        let limits = wire.limits();
        let request_id = RequestId::decode(reader)?;
        let count = bounded_len(reader, limits.max_sync_blocks)?;
        let mut blocks = Vec::with_capacity(count);
        for _ in 0..count {
            blocks.push(Block::decode_with(reader, wire)?);
        }
        let tip_qc = Option::decode(reader)?;
        // D-177: version 2 only, present only when not empty, at most one
        // per block.
        let mut certificates = Vec::new();
        if wire.is_v2() && reader.remaining() > 0 {
            let count = bounded_len(reader, limits.max_sync_blocks)?;
            if count == 0 {
                return Err(DecodeError::Invalid("an empty certificate list is absent"));
            }
            for _ in 0..count {
                certificates.push(crate::state_cert::StateCertificate::decode_with(
                    reader, wire,
                )?);
            }
        }
        Ok(Self {
            request_id,
            blocks,
            tip_qc,
            certificates,
        })
    }
}

/// The consensus message envelope. Sender authentication and chain binding of
/// the envelope are transport concerns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConsensusMsg {
    Proposal(Box<Proposal>),
    Vote(Vote),
    Timeout(TimeoutMsg),
    TimeoutCertificate(TimeoutCertificate),
    NewView(NewView),
    SyncRequest(SyncRequest),
    SyncResponse(SyncResponse),
    /// Transactions a node admitted from its clients, forwarded once to every
    /// validator (D-87). Not consensus data: the reducer ignores it, and each
    /// entry is checked again by the receiver's mempool.
    Transactions(Payload),
    /// A validator's signed state root at a certified height (D-127). Not
    /// consensus data: the reducer ignores it.
    StateVote(crate::state_cert::StateVote),
    /// Asks for a certified checkpoint (D-130); the reducer ignores it.
    SnapshotRequest(crate::state_cert::SnapshotRequest),
    /// A certified checkpoint, or none (D-130); the reducer ignores it.
    SnapshotResponse(crate::state_cert::SnapshotResponse),
    /// A set change a node admitted from an operator, forwarded once to
    /// the epoch's validators so whoever leads proposes it (D-173); version
    /// 2 only. Not consensus data: the reducer ignores it.
    SetChange(crate::epoch::SetChange),
    /// Payload entries other than transactions, each with its kind byte
    /// (wallet actions and agent transactions, D-212), admitted from clients
    /// and forwarded once like transactions (D-87, D-214); version 4 only.
    /// Not consensus data: the reducer ignores it.
    Entries(Payload),
}

impl ConsensusMsg {
    /// The epoch a consensus message belongs to (D-151 B3): proposals,
    /// votes, timeouts, timeout certificates and new-views. Sync, gossip,
    /// state votes and checkpoint messages belong to none.
    pub fn epoch(&self) -> Option<EpochNumber> {
        match self {
            Self::Proposal(p) => Some(p.block.header.epoch),
            Self::Vote(v) => Some(v.epoch),
            Self::Timeout(t) => Some(t.timeout.epoch),
            Self::TimeoutCertificate(tc) => Some(tc.epoch),
            Self::NewView(n) => Some(match &n.high_qc {
                ParentCertificate::Genesis => EpochNumber::ZERO,
                ParentCertificate::EpochStart(epoch) => *epoch,
                ParentCertificate::Quorum(qc) => qc.epoch,
            }),
            Self::SyncRequest(_)
            | Self::SyncResponse(_)
            | Self::Transactions(_)
            | Self::StateVote(_)
            | Self::SnapshotRequest(_)
            | Self::SnapshotResponse(_)
            | Self::SetChange(_)
            | Self::Entries(_) => None,
        }
    }
}

impl Encode for ConsensusMsg {
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Self::Proposal(m) => {
                out.push(0);
                m.encode(out);
            }
            Self::Vote(m) => {
                out.push(1);
                m.encode(out);
            }
            Self::Timeout(m) => {
                out.push(2);
                m.encode(out);
            }
            Self::TimeoutCertificate(m) => {
                out.push(3);
                m.encode(out);
            }
            Self::NewView(m) => {
                out.push(4);
                m.encode(out);
            }
            Self::SyncRequest(m) => {
                out.push(5);
                m.encode(out);
            }
            Self::SyncResponse(m) => {
                out.push(6);
                m.encode(out);
            }
            Self::Transactions(m) => {
                out.push(7);
                m.encode(out);
            }
            Self::StateVote(m) => {
                out.push(8);
                m.encode(out);
            }
            Self::SnapshotRequest(m) => {
                out.push(9);
                m.encode(out);
            }
            Self::SnapshotResponse(m) => {
                out.push(10);
                m.encode(out);
            }
            Self::SetChange(m) => {
                out.push(11);
                m.encode(out);
            }
            Self::Entries(m) => {
                out.push(12);
                m.encode(out);
            }
        }
    }
}

impl DecodeWith for ConsensusMsg {
    fn decode_with(reader: &mut Reader<'_>, wire: &Wire) -> Result<Self, DecodeError> {
        Ok(match u8::decode(reader)? {
            0 => Self::Proposal(Box::new(Proposal::decode_with(reader, wire)?)),
            1 => Self::Vote(Vote::decode(reader)?),
            2 => Self::Timeout(TimeoutMsg::decode_with(reader, wire)?),
            3 => Self::TimeoutCertificate(TimeoutCertificate::decode(reader)?),
            4 => Self::NewView(NewView::decode_with(reader, wire)?),
            5 => Self::SyncRequest(SyncRequest::decode_with(reader, wire)?),
            6 => Self::SyncResponse(SyncResponse::decode_with(reader, wire)?),
            7 => Self::Transactions(Payload::decode_with(reader, wire)?),
            8 => Self::StateVote(crate::state_cert::StateVote::decode_with(reader, wire)?),
            9 => Self::SnapshotRequest(crate::state_cert::SnapshotRequest::decode_with(
                reader, wire,
            )?),
            10 => Self::SnapshotResponse(crate::state_cert::SnapshotResponse::decode_with(
                reader, wire,
            )?),
            11 if wire.is_v2() => Self::SetChange(crate::epoch::SetChange::decode(reader)?),
            12 if wire.is_v4() => Self::Entries(Payload::decode_with(reader, wire)?),
            tag => {
                return Err(DecodeError::InvalidTag {
                    type_name: "ConsensusMsg",
                    tag,
                });
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bitmap::SignerBitmap;
    use crate::block::genesis_id;
    use crate::block::tests::{certify, child};
    use crate::cert::CertificateProof;
    use crate::params::{ProtocolLimits, decode_exact_with};
    use crate::payload::Payload;
    use crate::primitives::Digest;
    use crate::statement::TimeoutStatement;
    use crate::test_scheme::{FakeHasher, FakeScheme, FakeSigner, context, fake_set};
    use crate::validator::ValidatorSet;

    struct Net {
        set: ValidatorSet,
        signers: Vec<FakeSigner>,
        genesis: ParentRef,
    }

    impl Net {
        fn new() -> Self {
            let (set, signers) = fake_set(&[1, 1, 1, 1]);
            let genesis = ParentRef::genesis(genesis_id(&FakeHasher, &context(1)));
            Self {
                set,
                signers,
                genesis,
            }
        }

        fn validator(&self) -> BlockValidator<FakeHasher, FakeScheme> {
            BlockValidator::new(
                CertVerifier::new(context(1), &self.set, self.genesis.id, &FakeScheme),
                &FakeHasher,
                Wire::DEFAULT,
            )
        }

        fn leader(&self) -> ValidatorId {
            self.set.validators()[0].id()
        }

        fn propose(&self, block: Block, entry_tc: Option<TimeoutCertificate>) -> Proposal {
            Proposal::sign(block, entry_tc, &self.signers[0], &FakeHasher, &context(1))
        }

        fn tc(&self, view: u64) -> TimeoutCertificate {
            let statement = TimeoutStatement {
                context: context(1),
                epoch: EpochNumber::ZERO,
                view: Round::new(view),
            };
            TimeoutCertificate {
                epoch: EpochNumber::ZERO,
                view: Round::new(view),
                signers: SignerBitmap::from_indices(0..3, 4).unwrap(),
                proof: CertificateProof::Individual(
                    (0..3)
                        .map(|i| statement.sign_with(&self.signers[i]))
                        .collect(),
                ),
            }
        }

        fn block(&self, round: u64) -> Block {
            child(
                &self.set,
                &self.genesis,
                ParentCertificate::Genesis,
                round,
                Payload::new(vec![b"tx".to_vec()]),
            )
        }
    }

    #[test]
    fn happy_path_proposal_needs_no_entry_tc() {
        let net = Net::new();
        let v = net.validator();
        let ok = v
            .validate_proposal(net.propose(net.block(1), None), &net.genesis, net.leader())
            .unwrap();
        assert!(ok.entry_tc().is_none());
        assert_eq!(ok.to_proposal(), net.propose(net.block(1), None));

        // D-102: the D-13 leader that entered by TC attaches it even on
        // `QC_{v-1}`, and then it must be a valid TC for `v - 1` (there is no
        // TC for view 0, so a TC on a round-1 proposal is always refused).
        assert!(matches!(
            v.validate_proposal(
                net.propose(net.block(1), Some(net.tc(0))),
                &net.genesis,
                net.leader()
            ),
            Err(ProposalError::EntryTc(_))
        ));
        assert!(matches!(
            v.validate_proposal(
                net.propose(net.block(1), Some(net.tc(2))),
                &net.genesis,
                net.leader()
            ),
            Err(ProposalError::WrongEntryTc { .. })
        ));
    }

    #[test]
    fn proposal_after_timeout_needs_the_previous_view_tc() {
        let net = Net::new();
        let v = net.validator();
        let ok = v
            .validate_proposal(
                net.propose(net.block(3), Some(net.tc(2))),
                &net.genesis,
                net.leader(),
            )
            .unwrap();
        assert_eq!(ok.entry_tc().map(VerifiedTc::view), Some(Round::new(2)));

        assert_eq!(
            v.validate_proposal(net.propose(net.block(3), None), &net.genesis, net.leader()),
            Err(ProposalError::MissingEntryEvidence)
        );
        assert_eq!(
            v.validate_proposal(
                net.propose(net.block(3), Some(net.tc(1))),
                &net.genesis,
                net.leader()
            ),
            Err(ProposalError::WrongEntryTc {
                expected: Round::new(2),
                found: Round::new(1)
            })
        );
        let mut weak = net.tc(2);
        weak.signers = SignerBitmap::from_indices(0..2, 4).unwrap();
        let CertificateProof::Individual(sigs) = &mut weak.proof;
        sigs.pop();
        assert!(matches!(
            v.validate_proposal(
                net.propose(net.block(3), Some(weak)),
                &net.genesis,
                net.leader()
            ),
            Err(ProposalError::EntryTc(CertError::BelowQuorum { .. }))
        ));
    }

    #[test]
    fn proposal_must_come_from_the_leader_with_its_signature() {
        let net = Net::new();
        let v = net.validator();
        let other = net.set.validators()[1].id();
        assert_eq!(
            v.validate_proposal(net.propose(net.block(1), None), &net.genesis, other),
            Err(ProposalError::WrongLeader {
                expected: other,
                found: net.leader()
            })
        );
        let mut forged = net.propose(net.block(1), None);
        forged.signature = Proposal::sign(
            net.block(1),
            None,
            &net.signers[1],
            &FakeHasher,
            &context(1),
        )
        .signature;
        assert_eq!(
            v.validate_proposal(forged, &net.genesis, net.leader()),
            Err(ProposalError::BadSignature)
        );
        let mut tampered = net.propose(net.block(1), None);
        tampered.block.header.round = Round::new(2);
        assert_eq!(
            v.validate_proposal(tampered, &net.genesis, net.leader()),
            Err(ProposalError::BadSignature)
        );
    }

    #[test]
    fn proposal_signature_checks_without_the_parent() {
        let net = Net::new();
        let v = net.validator();
        let proposal = net.propose(net.block(1), None);
        let id = v
            .validate_proposal(proposal.clone(), &net.genesis, net.leader())
            .unwrap()
            .block()
            .id();
        let signed = v
            .verify_proposal_signature(proposal.clone(), net.leader())
            .unwrap();
        assert_eq!(signed.block_id(), id);
        assert_eq!(
            v.validate_signed_proposal(signed, &net.genesis)
                .map(|p| p.block().id()),
            Ok(id)
        );
        let other = net.set.validators()[1].id();
        assert!(matches!(
            v.verify_proposal_signature(proposal.clone(), other),
            Err(ProposalError::WrongLeader { .. })
        ));
        let mut tampered = proposal;
        tampered.block.header.height = Height::new(7);
        assert_eq!(
            v.verify_proposal_signature(tampered, net.leader()),
            Err(ProposalError::BadSignature)
        );
    }

    #[test]
    fn new_view_certificate_must_be_below_the_view() {
        let net = Net::new();
        let v = net.validator();
        let genesis_nv = NewView {
            view: Round::new(1),
            high_qc: ParentCertificate::Genesis,
        };
        assert!(v.certs().verify_new_view(&genesis_nv).is_ok());

        let qc = certify(
            &net.set,
            &net.signers,
            Round::new(4),
            BlockId::new(Digest::new([1; 32])),
        );
        let at_view = NewView {
            view: Round::new(4),
            high_qc: ParentCertificate::Quorum(qc.clone()),
        };
        assert_eq!(
            v.certs().verify_new_view(&at_view),
            Err(NewViewError::CertificateNotBelowView {
                view: Round::new(4),
                qc_view: Round::new(4)
            })
        );
        let above = NewView {
            view: Round::new(5),
            ..at_view
        };
        assert_eq!(
            v.certs()
                .verify_new_view(&above)
                .map(|n| n.high_qc().view()),
            Ok(Round::new(4))
        );
        assert_eq!(
            v.certs().verify_new_view(&NewView {
                view: Round::ZERO,
                high_qc: ParentCertificate::Genesis
            }),
            Err(NewViewError::CertificateNotBelowView {
                view: Round::ZERO,
                qc_view: Round::ZERO
            })
        );

        // An invalid certificate below the view: forged, or below quorum.
        let mut forged = qc.clone();
        let CertificateProof::Individual(sigs) = &mut forged.proof;
        sigs.swap(0, 1);
        assert!(matches!(
            v.certs().verify_new_view(&NewView {
                view: Round::new(5),
                high_qc: ParentCertificate::Quorum(forged)
            }),
            Err(NewViewError::Cert(CertError::BadSignature { .. }))
        ));
        let mut weak = qc;
        weak.signers = SignerBitmap::from_indices(0..2, 4).unwrap();
        let CertificateProof::Individual(sigs) = &mut weak.proof;
        sigs.truncate(2);
        assert!(matches!(
            v.certs().verify_new_view(&NewView {
                view: Round::new(5),
                high_qc: ParentCertificate::Quorum(weak)
            }),
            Err(NewViewError::Cert(CertError::BelowQuorum { .. }))
        ));
    }

    fn sync_request(max: u32) -> SyncRequest {
        SyncRequest {
            request_id: RequestId::new(7),
            kind: SyncKind::Committed {
                from_height: Height::new(3),
                max,
            },
        }
    }

    #[test]
    fn sync_limits_are_enforced_while_decoding() {
        let limits = Wire::new(
            0,
            ProtocolLimits {
                max_sync_blocks: 2,
                ..ProtocolLimits::DEFAULT
            },
        );
        let decode =
            |m: &SyncRequest| decode_exact_with::<SyncRequest>(&m.to_canonical_bytes(), &limits);
        assert_eq!(decode(&sync_request(2)), Ok(sync_request(2)));
        assert_eq!(
            decode(&sync_request(3)),
            Err(DecodeError::LengthLimit { len: 3, max: 2 })
        );
        assert_eq!(
            decode(&sync_request(0)),
            Err(DecodeError::Invalid("sync request for zero blocks"))
        );
        let mut bad_kind = sync_request(1).to_canonical_bytes();
        bad_kind[8] = 2;
        assert_eq!(
            decode_exact_with::<SyncRequest>(&bad_kind, &limits),
            Err(DecodeError::InvalidTag {
                type_name: "SyncKind",
                tag: 2
            })
        );

        let net = Net::new();
        let response = |n| SyncResponse {
            request_id: RequestId::new(7),
            blocks: vec![net.block(1); n],
            tip_qc: None,
            certificates: Vec::new(),
        };
        let decode =
            |m: &SyncResponse| decode_exact_with::<SyncResponse>(&m.to_canonical_bytes(), &limits);
        assert_eq!(decode(&response(2)), Ok(response(2)));
        assert_eq!(
            decode(&response(3)),
            Err(DecodeError::LengthLimit { len: 3, max: 2 })
        );
    }

    #[test]
    fn envelope_round_trips_every_variant_and_rejects_unknown_tags() {
        let net = Net::new();
        let qc = certify(
            &net.set,
            &net.signers,
            Round::new(1),
            BlockId::new(Digest::new([1; 32])),
        );
        let vote = Vote {
            epoch: EpochNumber::ZERO,
            view: Round::new(1),
            block_id: BlockId::new(Digest::new([1; 32])),
            voter: net.leader(),
            signature: SignatureBytes::new([3; 64]),
        };
        let timeout = Timeout {
            epoch: EpochNumber::ZERO,
            view: Round::new(1),
            sender: net.leader(),
            signature: SignatureBytes::new([4; 64]),
        };
        let messages = [
            ConsensusMsg::Proposal(Box::new(net.propose(net.block(3), Some(net.tc(2))))),
            ConsensusMsg::Vote(vote),
            ConsensusMsg::Timeout(TimeoutMsg {
                timeout,
                high_qc: ParentCertificate::Quorum(qc.clone()),
            }),
            ConsensusMsg::TimeoutCertificate(net.tc(2)),
            ConsensusMsg::NewView(NewView {
                view: Round::new(2),
                high_qc: ParentCertificate::Quorum(qc.clone()),
            }),
            ConsensusMsg::SyncRequest(sync_request(4)),
            ConsensusMsg::SyncResponse(SyncResponse {
                request_id: RequestId::new(7),
                blocks: vec![net.block(1)],
                tip_qc: Some(qc),
                certificates: Vec::new(),
            }),
            ConsensusMsg::Transactions(Payload::new(vec![b"tx".to_vec(), Vec::new()])),
        ];
        for (tag, message) in messages.into_iter().enumerate() {
            let bytes = message.to_canonical_bytes();
            assert_eq!(usize::from(bytes[0]), tag);
            assert_eq!(
                decode_exact_with::<ConsensusMsg>(&bytes, &Wire::DEFAULT),
                Ok(message)
            );
            for cut in [1, bytes.len() / 2, bytes.len() - 1] {
                assert!(decode_exact_with::<ConsensusMsg>(&bytes[..cut], &Wire::DEFAULT).is_err());
            }
        }
        assert_eq!(
            decode_exact_with::<ConsensusMsg>(&[11], &Wire::DEFAULT),
            Err(DecodeError::InvalidTag {
                type_name: "ConsensusMsg",
                tag: 11
            })
        );
    }

    proptest::proptest! {
        #[test]
        fn decoding_arbitrary_bytes_never_panics(bytes: Vec<u8>) {
            let _ = decode_exact_with::<ConsensusMsg>(&bytes, &Wire::DEFAULT);
        }
    }
}
