//! Votes, timeouts, and their certificates, with verification against one
//! epoch's validator set.
//!
//! Raw records come from the wire and are untrusted. `Verified*` wrappers are
//! constructed only by [`CertVerifier`], keep the context they were checked
//! under, and expose their contents read-only.

use std::fmt;

use crate::bitmap::{BitmapError, SignerBitmap};
use crate::codec::{Decode, DecodeError, Encode, Reader};
use crate::context::ProtocolContext;
use crate::primitives::{BlockId, EpochNumber, Round, SignatureBytes, ValidatorId};
use crate::scheme::{SignatureCheck, Verifier};
use crate::statement::{Statement, TimeoutStatement, VoteStatement};
use crate::validator::ValidatorSet;

/// Signatures backing a certificate. Version 0 accepts only individual
/// Ed25519 signatures (tag `0x00`), one per signer in ascending index order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CertificateProof {
    Individual(Vec<SignatureBytes>),
}

impl CertificateProof {
    const INDIVIDUAL: u8 = 0;

    pub(crate) fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Self::Individual(signatures) => {
                out.push(Self::INDIVIDUAL);
                for signature in signatures {
                    signature.encode(out);
                }
            }
        }
    }

    /// The signature count is not on the wire: it is the bitmap's popcount.
    pub(crate) fn decode(
        reader: &mut Reader<'_>,
        signers: SignerBitmap,
    ) -> Result<Self, DecodeError> {
        match u8::decode(reader)? {
            Self::INDIVIDUAL => {
                let count = signers.count() as usize;
                let mut signatures = Vec::with_capacity(count);
                for _ in 0..count {
                    signatures.push(SignatureBytes::decode(reader)?);
                }
                Ok(Self::Individual(signatures))
            }
            tag => Err(DecodeError::InvalidTag {
                type_name: "CertificateProof",
                tag,
            }),
        }
    }
}

/// `epoch ‖ view ‖ block_id ‖ signers ‖ proof`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuorumCertificate {
    pub epoch: EpochNumber,
    pub view: Round,
    pub block_id: BlockId,
    pub signers: SignerBitmap,
    pub proof: CertificateProof,
}

/// `epoch ‖ view ‖ signers ‖ proof`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimeoutCertificate {
    pub epoch: EpochNumber,
    pub view: Round,
    pub signers: SignerBitmap,
    pub proof: CertificateProof,
}

/// A block's `justify`: tag `0x00` for the genesis certificate, `0x01` for a
/// QC, `0x02 ‖ epoch` for the start of epoch `epoch > 0` (D-166), pinned like
/// genesis to that epoch's root, the closing block of the epoch before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParentCertificate {
    Genesis,
    Quorum(QuorumCertificate),
    EpochStart(EpochNumber),
}

impl ParentCertificate {
    /// View of the certificate; genesis and epoch starts are view 0.
    pub fn view(&self) -> Round {
        match self {
            Self::Genesis | Self::EpochStart(_) => Round::ZERO,
            Self::Quorum(qc) => qc.view,
        }
    }
}

impl Encode for QuorumCertificate {
    fn encode(&self, out: &mut Vec<u8>) {
        self.epoch.encode(out);
        self.view.encode(out);
        self.block_id.encode(out);
        self.signers.encode(out);
        self.proof.encode(out);
    }
}

impl Decode for QuorumCertificate {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let epoch = EpochNumber::decode(reader)?;
        let view = Round::decode(reader)?;
        let block_id = BlockId::decode(reader)?;
        let signers = SignerBitmap::decode(reader)?;
        let proof = CertificateProof::decode(reader, signers)?;
        Ok(Self {
            epoch,
            view,
            block_id,
            signers,
            proof,
        })
    }
}

impl Encode for TimeoutCertificate {
    fn encode(&self, out: &mut Vec<u8>) {
        self.epoch.encode(out);
        self.view.encode(out);
        self.signers.encode(out);
        self.proof.encode(out);
    }
}

impl Decode for TimeoutCertificate {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let epoch = EpochNumber::decode(reader)?;
        let view = Round::decode(reader)?;
        let signers = SignerBitmap::decode(reader)?;
        let proof = CertificateProof::decode(reader, signers)?;
        Ok(Self {
            epoch,
            view,
            signers,
            proof,
        })
    }
}

impl Encode for ParentCertificate {
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Self::Genesis => out.push(0),
            Self::Quorum(qc) => {
                out.push(1);
                qc.encode(out);
            }
            Self::EpochStart(epoch) => {
                out.push(2);
                epoch.encode(out);
            }
        }
    }
}

impl Decode for ParentCertificate {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        match u8::decode(reader)? {
            0 => Ok(Self::Genesis),
            1 => QuorumCertificate::decode(reader).map(Self::Quorum),
            // Epoch 0 starts with the genesis certificate: one encoding each.
            2 => match EpochNumber::decode(reader)? {
                EpochNumber::ZERO => Err(DecodeError::Invalid("epoch start of epoch 0")),
                epoch => Ok(Self::EpochStart(epoch)),
            },
            tag => Err(DecodeError::InvalidTag {
                type_name: "ParentCertificate",
                tag,
            }),
        }
    }
}

/// On the wire, `EpochStart` (tag 2) exists from version 2 only: earlier
/// versions refuse the tag, as they have no epochs to start.
impl crate::params::DecodeWith for ParentCertificate {
    fn decode_with(
        reader: &mut Reader<'_>,
        wire: &crate::params::Wire,
    ) -> Result<Self, DecodeError> {
        match Self::decode(reader)? {
            Self::EpochStart(_) if !wire.is_v2() => Err(DecodeError::InvalidTag {
                type_name: "ParentCertificate",
                tag: 2,
            }),
            cert => Ok(cert),
        }
    }
}

/// `epoch ‖ view ‖ block_id ‖ voter ‖ signature`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vote {
    pub epoch: EpochNumber,
    pub view: Round,
    pub block_id: BlockId,
    pub voter: ValidatorId,
    pub signature: SignatureBytes,
}

/// `epoch ‖ view ‖ sender ‖ signature`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timeout {
    pub epoch: EpochNumber,
    pub view: Round,
    pub sender: ValidatorId,
    pub signature: SignatureBytes,
}

impl Encode for Vote {
    fn encode(&self, out: &mut Vec<u8>) {
        self.epoch.encode(out);
        self.view.encode(out);
        self.block_id.encode(out);
        self.voter.encode(out);
        self.signature.encode(out);
    }
}

impl Decode for Vote {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            epoch: EpochNumber::decode(reader)?,
            view: Round::decode(reader)?,
            block_id: BlockId::decode(reader)?,
            voter: ValidatorId::decode(reader)?,
            signature: SignatureBytes::decode(reader)?,
        })
    }
}

impl Encode for Timeout {
    fn encode(&self, out: &mut Vec<u8>) {
        self.epoch.encode(out);
        self.view.encode(out);
        self.sender.encode(out);
        self.signature.encode(out);
    }
}

impl Decode for Timeout {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            epoch: EpochNumber::decode(reader)?,
            view: Round::decode(reader)?,
            sender: ValidatorId::decode(reader)?,
            signature: SignatureBytes::decode(reader)?,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CertError {
    WrongEpoch {
        expected: EpochNumber,
        found: EpochNumber,
    },
    /// Live views start at 1; genesis has its own certificate variant.
    ZeroView,
    Signers(BitmapError),
    SignatureCount {
        signers: u32,
        signatures: usize,
    },
    BelowQuorum {
        power: u128,
        quorum: u128,
    },
    /// Invalid signature from the validator at this canonical index.
    BadSignature {
        index: usize,
    },
    UnknownValidator(ValidatorId),
    /// The genesis certificate justifies only a child of the genesis block,
    /// an epoch start only a child of its epoch's root (D-166), and each only
    /// in its own epoch.
    GenesisMismatch,
    /// The certificate is for a different block than the one it must certify.
    WrongBlock {
        expected: BlockId,
        found: BlockId,
    },
    /// Statements being assembled into one certificate differ in context,
    /// epoch, or view.
    MixedStatements,
    /// A state vote or certificate for a height that is not certified
    /// (zero, or not a multiple of `CERTIFY_EVERY`, D-128).
    UncertifiedHeight(u64),
    /// A state claim under a commitment this chain does not certify: 1
    /// always, 2 from version 3 (D-203).
    UnknownCommitment(u8),
}

impl fmt::Display for CertError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongEpoch { expected, found } => {
                write!(f, "epoch {found}, expected {expected}")
            }
            Self::ZeroView => write!(f, "certificate for view 0"),
            Self::Signers(e) => e.fmt(f),
            Self::SignatureCount {
                signers,
                signatures,
            } => write!(f, "{signatures} signatures for {signers} signers"),
            Self::BelowQuorum { power, quorum } => {
                write!(f, "signer power {power} below quorum {quorum}")
            }
            Self::BadSignature { index } => write!(f, "bad signature from validator {index}"),
            Self::UnknownValidator(id) => write!(f, "unknown validator {id}"),
            Self::GenesisMismatch => {
                write!(f, "root certificate for another parent or epoch")
            }
            Self::WrongBlock { expected, found } => {
                write!(f, "certificate for block {found}, expected {expected}")
            }
            Self::MixedStatements => write!(f, "statements differ in context, epoch, or view"),
            Self::UncertifiedHeight(h) => write!(f, "height {h} is not a certified height"),
            Self::UnknownCommitment(c) => {
                write!(f, "commitment {c} is not certified on this chain")
            }
        }
    }
}

impl std::error::Error for CertError {}

/// A QC whose signers hold quorum power in its epoch and whose signatures are
/// valid under its context.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedQc {
    qc: QuorumCertificate,
    context: ProtocolContext,
    power: u128,
}

impl VerifiedQc {
    pub fn qc(&self) -> &QuorumCertificate {
        &self.qc
    }

    pub fn context(&self) -> &ProtocolContext {
        &self.context
    }

    pub fn epoch(&self) -> EpochNumber {
        self.qc.epoch
    }

    pub fn view(&self) -> Round {
        self.qc.view
    }

    pub fn block_id(&self) -> BlockId {
        self.qc.block_id
    }

    pub fn signers(&self) -> SignerBitmap {
        self.qc.signers
    }

    pub fn power(&self) -> u128 {
        self.power
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedTc {
    tc: TimeoutCertificate,
    context: ProtocolContext,
    power: u128,
}

impl VerifiedTc {
    pub fn tc(&self) -> &TimeoutCertificate {
        &self.tc
    }

    pub fn context(&self) -> &ProtocolContext {
        &self.context
    }

    pub fn epoch(&self) -> EpochNumber {
        self.tc.epoch
    }

    pub fn view(&self) -> Round {
        self.tc.view
    }

    pub fn power(&self) -> u128 {
        self.power
    }
}

/// A verified `justify`. The genesis variant is pinned to the genesis block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VerifiedParent {
    Genesis {
        genesis_id: BlockId,
    },
    Quorum(VerifiedQc),
    /// The start of `epoch` on its root (D-166).
    EpochStart {
        root: BlockId,
        epoch: EpochNumber,
    },
}

impl VerifiedParent {
    pub fn view(&self) -> Round {
        match self {
            Self::Genesis { .. } | Self::EpochStart { .. } => Round::ZERO,
            Self::Quorum(qc) => qc.view(),
        }
    }

    pub fn block_id(&self) -> BlockId {
        match self {
            Self::Genesis { genesis_id } => *genesis_id,
            Self::EpochStart { root, .. } => *root,
            Self::Quorum(qc) => qc.block_id(),
        }
    }

    pub fn to_raw(&self) -> ParentCertificate {
        match self {
            Self::Genesis { .. } => ParentCertificate::Genesis,
            Self::EpochStart { epoch, .. } => ParentCertificate::EpochStart(*epoch),
            Self::Quorum(qc) => ParentCertificate::Quorum(qc.qc.clone()),
        }
    }

    /// Whether this is an epoch's root certificate (genesis or an epoch
    /// start), view 0.
    pub fn is_root(&self) -> bool {
        !matches!(self, Self::Quorum(_))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VerifiedVote {
    vote: Vote,
    context: ProtocolContext,
    index: usize,
}

impl VerifiedVote {
    pub fn vote(&self) -> &Vote {
        &self.vote
    }

    pub fn context(&self) -> &ProtocolContext {
        &self.context
    }

    pub fn view(&self) -> Round {
        self.vote.view
    }

    pub fn block_id(&self) -> BlockId {
        self.vote.block_id
    }

    /// The voter's canonical index, its bit in a signer bitmap.
    pub fn index(&self) -> usize {
        self.index
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VerifiedTimeout {
    timeout: Timeout,
    context: ProtocolContext,
    index: usize,
}

impl VerifiedTimeout {
    pub fn timeout(&self) -> &Timeout {
        &self.timeout
    }

    pub fn context(&self) -> &ProtocolContext {
        &self.context
    }

    pub fn epoch(&self) -> EpochNumber {
        self.timeout.epoch
    }

    pub fn view(&self) -> Round {
        self.timeout.view
    }

    /// The sender's canonical index, its bit in a signer bitmap.
    pub fn index(&self) -> usize {
        self.index
    }
}

/// Verifies certificates and signed messages for one epoch.
/// Owns its set and verifier (D-165): cheap clones, so a runtime can hold
/// one per epoch.
#[derive(Clone, Debug)]
pub struct CertVerifier<V> {
    context: ProtocolContext,
    set: ValidatorSet,
    genesis_id: BlockId,
    /// The epoch's root: genesis for epoch 0, else the closing block of the
    /// epoch before (D-166).
    root: BlockId,
    verifier: V,
}

impl<V: Verifier> CertVerifier<V> {
    pub fn new(
        context: ProtocolContext,
        set: &ValidatorSet,
        genesis_id: BlockId,
        verifier: &V,
    ) -> Self {
        Self {
            context,
            set: set.clone(),
            genesis_id,
            root: genesis_id,
            verifier: verifier.clone(),
        }
    }

    /// The verifier of the epoch `set` runs, rooted at `root` (D-165,
    /// D-166): same chain, context and verifier.
    #[must_use]
    pub fn for_epoch(&self, set: &ValidatorSet, root: BlockId) -> Self {
        Self {
            context: self.context,
            set: set.clone(),
            genesis_id: self.genesis_id,
            root: if set.epoch() == EpochNumber::ZERO {
                self.genesis_id
            } else {
                root
            },
            verifier: self.verifier.clone(),
        }
    }

    /// The epoch's root block: genesis for epoch 0.
    pub fn root(&self) -> BlockId {
        self.root
    }

    /// The certificate that justifies the epoch's first block (D-166).
    pub fn root_certificate(&self) -> VerifiedParent {
        if self.set.epoch() == EpochNumber::ZERO {
            VerifiedParent::Genesis {
                genesis_id: self.genesis_id,
            }
        } else {
            VerifiedParent::EpochStart {
                root: self.root,
                epoch: self.set.epoch(),
            }
        }
    }

    /// `cert` as this epoch's root certificate, if it is one.
    fn root_cert(&self, cert: &ParentCertificate) -> Option<VerifiedParent> {
        (cert.view() == Round::ZERO
            && !matches!(cert, ParentCertificate::Quorum(_))
            && *cert == self.root_certificate().to_raw())
        .then(|| self.root_certificate())
    }

    pub fn context(&self) -> &ProtocolContext {
        &self.context
    }

    pub fn set(&self) -> &ValidatorSet {
        &self.set
    }

    pub fn genesis_id(&self) -> BlockId {
        self.genesis_id
    }

    pub fn verifier(&self) -> &V {
        &self.verifier
    }

    pub fn verify_qc(&self, qc: &QuorumCertificate) -> Result<VerifiedQc, CertError> {
        self.check_slot(qc.epoch, qc.view)?;
        let statement = VoteStatement {
            context: self.context,
            epoch: qc.epoch,
            view: qc.view,
            block_id: qc.block_id,
        };
        let power = self.check_signers(qc.signers, &qc.proof, &statement)?;
        Ok(VerifiedQc {
            qc: qc.clone(),
            context: self.context,
            power,
        })
    }

    pub fn verify_tc(&self, tc: &TimeoutCertificate) -> Result<VerifiedTc, CertError> {
        self.check_slot(tc.epoch, tc.view)?;
        let statement = TimeoutStatement {
            context: self.context,
            epoch: tc.epoch,
            view: tc.view,
        };
        let power = self.check_signers(tc.signers, &tc.proof, &statement)?;
        Ok(VerifiedTc {
            tc: tc.clone(),
            context: self.context,
            power,
        })
    }

    /// Verifies a certificate on its own, as carried by `NewView` or sync.
    pub fn verify_certificate(
        &self,
        cert: &ParentCertificate,
    ) -> Result<VerifiedParent, CertError> {
        match cert {
            ParentCertificate::Genesis | ParentCertificate::EpochStart(_) => {
                self.root_cert(cert).ok_or(CertError::GenesisMismatch)
            }
            ParentCertificate::Quorum(qc) => self.verify_qc(qc).map(VerifiedParent::Quorum),
        }
    }

    /// Verifies a block's `justify`, which must certify `parent_id`.
    pub fn verify_parent(
        &self,
        cert: &ParentCertificate,
        parent_id: &BlockId,
    ) -> Result<VerifiedParent, CertError> {
        match cert {
            ParentCertificate::Genesis | ParentCertificate::EpochStart(_)
                if *parent_id != self.root =>
            {
                Err(CertError::GenesisMismatch)
            }
            ParentCertificate::Quorum(qc) if qc.block_id != *parent_id => {
                Err(CertError::WrongBlock {
                    expected: *parent_id,
                    found: qc.block_id,
                })
            }
            _ => self.verify_certificate(cert),
        }
    }

    pub fn verify_vote(&self, vote: &Vote) -> Result<VerifiedVote, CertError> {
        self.check_slot(vote.epoch, vote.view)?;
        let index = self.member(&vote.voter)?;
        let statement = VoteStatement {
            context: self.context,
            epoch: vote.epoch,
            view: vote.view,
            block_id: vote.block_id,
        };
        self.check_signature(index, &statement, &vote.signature)?;
        Ok(VerifiedVote {
            vote: *vote,
            context: self.context,
            index,
        })
    }

    pub fn verify_timeout(&self, timeout: &Timeout) -> Result<VerifiedTimeout, CertError> {
        self.check_slot(timeout.epoch, timeout.view)?;
        let index = self.member(&timeout.sender)?;
        let statement = TimeoutStatement {
            context: self.context,
            epoch: timeout.epoch,
            view: timeout.view,
        };
        self.check_signature(index, &statement, &timeout.signature)?;
        Ok(VerifiedTimeout {
            timeout: *timeout,
            context: self.context,
            index,
        })
    }

    /// Forms a quorum certificate from individually verified votes (Q1), with
    /// the same rules as [`Self::assemble_tc`]: one context, epoch, view, and
    /// block; distinct voters; quorum power; signatures in index order.
    pub fn assemble_qc(&self, votes: &[VerifiedVote]) -> Result<VerifiedQc, CertError> {
        let Some(first) = votes.first() else {
            return Err(CertError::BelowQuorum {
                power: 0,
                quorum: self.set.quorum(),
            });
        };
        let (epoch, view, block_id) = (first.vote.epoch, first.view(), first.block_id());
        self.check_slot(epoch, view)?;
        if votes.iter().any(|v| {
            v.context != self.context
                || v.vote.epoch != epoch
                || v.view() != view
                || v.block_id() != block_id
        }) {
            return Err(CertError::MixedStatements);
        }
        let signers = SignerBitmap::from_indices(votes.iter().map(|v| v.index), self.set.len())
            .map_err(CertError::Signers)?;
        let power = self.power_of(signers);
        if power < self.set.quorum() {
            return Err(CertError::BelowQuorum {
                power,
                quorum: self.set.quorum(),
            });
        }
        let mut ordered: Vec<&VerifiedVote> = votes.iter().collect();
        ordered.sort_by_key(|v| v.index);
        Ok(VerifiedQc {
            qc: QuorumCertificate {
                epoch,
                view,
                block_id,
                signers,
                proof: CertificateProof::Individual(
                    ordered.iter().map(|v| v.vote.signature).collect(),
                ),
            },
            context: self.context,
            power,
        })
    }

    pub(crate) fn power_of(&self, signers: SignerBitmap) -> u128 {
        let validators = self.set.validators();
        signers
            .iter()
            .map(|i| u128::from(validators[i].voting_power().get()))
            .sum()
    }

    /// Forms a timeout certificate from individually verified timeouts (O2).
    ///
    /// Signatures are not checked again: each [`VerifiedTimeout`] was checked
    /// when it was constructed. The context and epoch, which together fix the
    /// validator set, must match this verifier's, all timeouts must be for one
    /// view, senders must be distinct, and their power must reach quorum.
    /// Signatures are placed in ascending index order regardless of input order.
    pub fn assemble_tc(&self, timeouts: &[VerifiedTimeout]) -> Result<VerifiedTc, CertError> {
        let Some(first) = timeouts.first() else {
            return Err(CertError::BelowQuorum {
                power: 0,
                quorum: self.set.quorum(),
            });
        };
        let view = first.view();
        self.check_slot(first.epoch(), view)?;
        if timeouts
            .iter()
            .any(|t| t.context != self.context || t.epoch() != first.epoch() || t.view() != view)
        {
            return Err(CertError::MixedStatements);
        }
        let signers = SignerBitmap::from_indices(timeouts.iter().map(|t| t.index), self.set.len())
            .map_err(CertError::Signers)?;
        let validators = self.set.validators();
        let power: u128 = signers
            .iter()
            .map(|i| u128::from(validators[i].voting_power().get()))
            .sum();
        if power < self.set.quorum() {
            return Err(CertError::BelowQuorum {
                power,
                quorum: self.set.quorum(),
            });
        }
        let mut ordered: Vec<&VerifiedTimeout> = timeouts.iter().collect();
        ordered.sort_by_key(|t| t.index);
        Ok(VerifiedTc {
            tc: TimeoutCertificate {
                epoch: first.epoch(),
                view,
                signers,
                proof: CertificateProof::Individual(
                    ordered.iter().map(|t| t.timeout.signature).collect(),
                ),
            },
            context: self.context,
            power,
        })
    }

    pub(crate) fn check_slot(&self, epoch: EpochNumber, view: Round) -> Result<(), CertError> {
        if epoch != self.set.epoch() {
            return Err(CertError::WrongEpoch {
                expected: self.set.epoch(),
                found: epoch,
            });
        }
        if view == Round::ZERO {
            return Err(CertError::ZeroView);
        }
        Ok(())
    }

    pub(crate) fn member(&self, id: &ValidatorId) -> Result<usize, CertError> {
        self.set
            .index_of(id)
            .ok_or(CertError::UnknownValidator(*id))
    }

    /// Like [`Self::verify_parent`] without the signature checks: slot, signer
    /// bitmap, signature count, and quorum power. Only for a certificate whose
    /// bytes are authenticated by a hash chain to a verified anchor (D-80);
    /// see [`crate::BlockValidator::validate_anchored`].
    pub(crate) fn vouch_parent(
        &self,
        cert: &ParentCertificate,
        parent_id: &BlockId,
    ) -> Result<VerifiedParent, CertError> {
        match cert {
            ParentCertificate::Genesis | ParentCertificate::EpochStart(_)
                if *parent_id != self.root =>
            {
                Err(CertError::GenesisMismatch)
            }
            ParentCertificate::Genesis | ParentCertificate::EpochStart(_) => {
                self.root_cert(cert).ok_or(CertError::GenesisMismatch)
            }
            ParentCertificate::Quorum(qc) if qc.block_id != *parent_id => {
                Err(CertError::WrongBlock {
                    expected: *parent_id,
                    found: qc.block_id,
                })
            }
            ParentCertificate::Quorum(qc) => {
                self.check_slot(qc.epoch, qc.view)?;
                let power = self.check_shape(qc.signers, &qc.proof)?;
                Ok(VerifiedParent::Quorum(VerifiedQc {
                    qc: qc.clone(),
                    context: self.context,
                    power,
                }))
            }
        }
    }

    /// Checks the bitmap range, the quorum power, and every signature, in that
    /// order, so cheap rejections come before signature work. The signatures
    /// are checked as one batch (D-141); a failure names the lowest signer
    /// whose signature does not verify, as one-by-one checks would.
    pub(crate) fn check_signers<S: Statement>(
        &self,
        signers: SignerBitmap,
        proof: &CertificateProof,
        statement: &S,
    ) -> Result<u128, CertError> {
        let power = self.check_shape(signers, proof)?;
        let CertificateProof::Individual(signatures) = proof;
        let bytes = statement.to_canonical_bytes();
        let validators = self.set.validators();
        let checks: Vec<SignatureCheck<'_>> = signers
            .iter()
            .zip(signatures)
            .map(|(index, signature)| SignatureCheck {
                key: validators[index].public_key(),
                domain: S::DOMAIN,
                statement: &bytes,
                signature,
            })
            .collect();
        let results = self.verifier.verify_batch(&checks);
        if let Some((index, _)) = signers
            .iter()
            .zip(&results)
            .find(|(_, result)| result.is_err())
        {
            return Err(CertError::BadSignature { index });
        }
        Ok(power)
    }

    /// The bitmap range, one signature per signer, and quorum power.
    pub(crate) fn check_shape(
        &self,
        signers: SignerBitmap,
        proof: &CertificateProof,
    ) -> Result<u128, CertError> {
        signers
            .check_len(self.set.len())
            .map_err(CertError::Signers)?;
        let CertificateProof::Individual(signatures) = proof;
        if signatures.len() != signers.count() as usize {
            return Err(CertError::SignatureCount {
                signers: signers.count(),
                signatures: signatures.len(),
            });
        }
        let validators = self.set.validators();
        let power: u128 = signers
            .iter()
            .map(|i| u128::from(validators[i].voting_power().get()))
            .sum();
        if power < self.set.quorum() {
            return Err(CertError::BelowQuorum {
                power,
                quorum: self.set.quorum(),
            });
        }
        Ok(power)
    }

    pub(crate) fn check_signature(
        &self,
        index: usize,
        statement: &impl Statement,
        signature: &SignatureBytes,
    ) -> Result<(), CertError> {
        statement
            .verify_with(
                &self.verifier,
                self.set.validators()[index].public_key(),
                signature,
            )
            .map_err(|_| CertError::BadSignature { index })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::{DecodeLimits, decode_exact};
    use crate::primitives::Digest;
    use crate::test_scheme::{FakeScheme, FakeSigner, context, fake_set};

    const LIMITS: DecodeLimits = DecodeLimits::new(0, 0);

    fn block(byte: u8) -> BlockId {
        BlockId::new(Digest::new([byte; 32]))
    }

    fn genesis() -> BlockId {
        block(0xee)
    }

    fn qc(
        signers: &[FakeSigner],
        indices: &[usize],
        view: u64,
        block_id: BlockId,
    ) -> QuorumCertificate {
        let statement = VoteStatement {
            context: context(1),
            epoch: EpochNumber::ZERO,
            view: Round::new(view),
            block_id,
        };
        QuorumCertificate {
            epoch: EpochNumber::ZERO,
            view: Round::new(view),
            block_id,
            signers: SignerBitmap::from_indices(indices.iter().copied(), signers.len()).unwrap(),
            proof: CertificateProof::Individual(
                indices
                    .iter()
                    .map(|&i| statement.sign_with(&signers[i]))
                    .collect(),
            ),
        }
    }

    fn tc(signers: &[FakeSigner], indices: &[usize], view: u64) -> TimeoutCertificate {
        let statement = TimeoutStatement {
            context: context(1),
            epoch: EpochNumber::ZERO,
            view: Round::new(view),
        };
        TimeoutCertificate {
            epoch: EpochNumber::ZERO,
            view: Round::new(view),
            signers: SignerBitmap::from_indices(indices.iter().copied(), signers.len()).unwrap(),
            proof: CertificateProof::Individual(
                indices
                    .iter()
                    .map(|&i| statement.sign_with(&signers[i]))
                    .collect(),
            ),
        }
    }

    #[test]
    fn exact_quorum_passes_and_one_unit_below_fails() {
        let (set, signers) = fake_set(&[1, 1, 1, 1]);
        let verifier = CertVerifier::new(context(1), &set, genesis(), &FakeScheme);
        let ok = verifier
            .verify_qc(&qc(&signers, &[0, 1, 3], 1, block(1)))
            .unwrap();
        assert_eq!(ok.power(), 3);
        assert_eq!(ok.view(), Round::new(1));
        assert_eq!(
            verifier.verify_qc(&qc(&signers, &[0, 1], 1, block(1))),
            Err(CertError::BelowQuorum {
                power: 2,
                quorum: 3
            })
        );
    }

    #[test]
    fn weighted_power_decides_not_signer_count() {
        // W = 10, quorum 7. Whatever the canonical order, find the heavy index.
        let (set, signers) = fake_set(&[1, 1, 1, 7]);
        let verifier = CertVerifier::new(context(1), &set, genesis(), &FakeScheme);
        let heavy = (0..4)
            .find(|&i| set.validators()[i].voting_power().get() == 7)
            .unwrap();
        let light: Vec<_> = (0..4).filter(|&i| i != heavy).collect();
        assert_eq!(
            verifier.verify_qc(&qc(&signers, &light, 1, block(1))),
            Err(CertError::BelowQuorum {
                power: 3,
                quorum: 7
            })
        );
        assert!(
            verifier
                .verify_qc(&qc(&signers, &[heavy], 1, block(1)))
                .is_ok()
        );
    }

    #[test]
    fn rejects_malformed_certificates() {
        let (set, signers) = fake_set(&[1, 1, 1, 1]);
        let verifier = CertVerifier::new(context(1), &set, genesis(), &FakeScheme);
        let good = qc(&signers, &[0, 1, 2], 1, block(1));

        let mut high_bit = good.clone();
        high_bit.signers = SignerBitmap::from_bits(good.signers.bits() | 1 << 4);
        assert_eq!(
            verifier.verify_qc(&high_bit),
            Err(CertError::Signers(BitmapError::OutOfRange { index: 4 }))
        );

        let mut short = good.clone();
        let CertificateProof::Individual(sigs) = &mut short.proof;
        sigs.pop();
        assert_eq!(
            verifier.verify_qc(&short),
            Err(CertError::SignatureCount {
                signers: 3,
                signatures: 2
            })
        );

        let mut swapped = good.clone();
        let CertificateProof::Individual(sigs) = &mut swapped.proof;
        sigs.swap(0, 1);
        assert_eq!(
            verifier.verify_qc(&swapped),
            Err(CertError::BadSignature { index: 0 })
        );

        let mut other_block = good.clone();
        other_block.block_id = block(2);
        assert_eq!(
            verifier.verify_qc(&other_block),
            Err(CertError::BadSignature { index: 0 })
        );

        let mut other_view = good.clone();
        other_view.view = Round::new(2);
        assert_eq!(
            verifier.verify_qc(&other_view),
            Err(CertError::BadSignature { index: 0 })
        );

        let mut other_epoch = good.clone();
        other_epoch.epoch = EpochNumber::new(1);
        assert_eq!(
            verifier.verify_qc(&other_epoch),
            Err(CertError::WrongEpoch {
                expected: EpochNumber::ZERO,
                found: EpochNumber::new(1)
            })
        );

        let other_chain = CertVerifier::new(context(2), &set, genesis(), &FakeScheme);
        assert_eq!(
            other_chain.verify_qc(&good),
            Err(CertError::BadSignature { index: 0 })
        );

        let empty = QuorumCertificate {
            signers: SignerBitmap::EMPTY,
            proof: CertificateProof::Individual(vec![]),
            ..good.clone()
        };
        assert_eq!(
            verifier.verify_qc(&empty),
            Err(CertError::BelowQuorum {
                power: 0,
                quorum: 3
            })
        );
        assert_eq!(
            verifier.verify_qc(&qc(&signers, &[0, 1, 2], 0, genesis())),
            Err(CertError::ZeroView)
        );
    }

    #[test]
    fn timeout_certificate_signs_only_the_view() {
        let (set, signers) = fake_set(&[1, 1, 1, 1]);
        let verifier = CertVerifier::new(context(1), &set, genesis(), &FakeScheme);
        let good = tc(&signers, &[1, 2, 3], 5);
        assert_eq!(
            verifier.verify_tc(&tc(&signers, &[1, 2, 3], 0)),
            Err(CertError::ZeroView)
        );
        assert_eq!(
            verifier.verify_tc(&good).map(|t| t.view()),
            Ok(Round::new(5))
        );

        let mut other_view = good.clone();
        other_view.view = Round::new(6);
        assert_eq!(
            verifier.verify_tc(&other_view),
            Err(CertError::BadSignature { index: 1 })
        );
        assert_eq!(
            verifier.verify_tc(&tc(&signers, &[1, 2], 5)),
            Err(CertError::BelowQuorum {
                power: 2,
                quorum: 3
            })
        );

        // A vote signature for the same view is not a timeout signature.
        let vote_qc = qc(&signers, &[1, 2, 3], 5, block(1));
        let forged = TimeoutCertificate {
            proof: vote_qc.proof,
            ..good.clone()
        };
        assert_eq!(
            verifier.verify_tc(&forged),
            Err(CertError::BadSignature { index: 1 })
        );

        // Another chain's verifier refuses the whole certificate, and another
        // epoch's label is refused for a certificate and a single timeout.
        let other_chain = CertVerifier::new(context(2), &set, genesis(), &FakeScheme);
        assert_eq!(
            other_chain.verify_tc(&good),
            Err(CertError::BadSignature { index: 1 })
        );
        let wrong_epoch = CertError::WrongEpoch {
            expected: EpochNumber::ZERO,
            found: EpochNumber::new(1),
        };
        let mut other_epoch = good;
        other_epoch.epoch = EpochNumber::new(1);
        assert_eq!(verifier.verify_tc(&other_epoch), Err(wrong_epoch.clone()));
        let timeout = Timeout {
            epoch: EpochNumber::new(1),
            ..signed_timeout(&signers, &set, 1, 5)
        };
        assert_eq!(verifier.verify_timeout(&timeout), Err(wrong_epoch));
    }

    fn signed_timeout(
        signers: &[FakeSigner],
        set: &ValidatorSet,
        index: usize,
        view: u64,
    ) -> Timeout {
        Timeout {
            epoch: EpochNumber::ZERO,
            view: Round::new(view),
            sender: set.validators()[index].id(),
            signature: TimeoutStatement {
                context: context(1),
                epoch: EpochNumber::ZERO,
                view: Round::new(view),
            }
            .sign_with(&signers[index]),
        }
    }

    #[test]
    fn assembled_timeout_certificate_matches_the_signed_one() {
        let (set, signers) = fake_set(&[1, 2, 3, 4]);
        let verifier = CertVerifier::new(context(1), &set, genesis(), &FakeScheme);
        let timeout_at = |index, view| {
            verifier
                .verify_timeout(&signed_timeout(&signers, &set, index, view))
                .unwrap()
        };
        // Input order does not matter; the result is the canonical certificate.
        let senders = [3, 0, 2];
        let timeouts: Vec<_> = senders.iter().map(|&i| timeout_at(i, 7)).collect();
        let assembled = verifier.assemble_tc(&timeouts).unwrap();
        let expected = verifier.verify_tc(&tc(&signers, &[0, 2, 3], 7)).unwrap();
        assert_eq!(assembled, expected);

        let power_of = |indices: &[usize]| -> u128 {
            indices
                .iter()
                .map(|&i| u128::from(set.validators()[i].voting_power().get()))
                .sum()
        };
        let quorum = set.quorum();
        let mut below: Vec<usize> = (0..set.len()).collect();
        below.sort_by_key(|&i| set.validators()[i].voting_power());
        while power_of(&below) >= quorum {
            below.pop();
        }
        let below_timeouts: Vec<_> = below.iter().map(|&i| timeout_at(i, 7)).collect();
        assert_eq!(
            verifier.assemble_tc(&below_timeouts),
            Err(CertError::BelowQuorum {
                power: power_of(&below),
                quorum
            })
        );
        assert_eq!(
            verifier.assemble_tc(&[]),
            Err(CertError::BelowQuorum { power: 0, quorum })
        );

        let all: Vec<usize> = (0..set.len()).collect();
        let mut mixed: Vec<_> = all.iter().map(|&i| timeout_at(i, 7)).collect();
        mixed[1] = timeout_at(1, 8);
        assert_eq!(
            verifier.assemble_tc(&mixed),
            Err(CertError::MixedStatements)
        );

        let mut duplicated: Vec<_> = all.iter().map(|&i| timeout_at(i, 7)).collect();
        duplicated.push(timeout_at(0, 7));
        assert!(matches!(
            verifier.assemble_tc(&duplicated),
            Err(CertError::Signers(_))
        ));

        // A timeout verified under another chain cannot join this certificate.
        let other = CertVerifier::new(context(2), &set, genesis(), &FakeScheme);
        let foreign = other.verify_timeout(&Timeout {
            signature: TimeoutStatement {
                context: context(2),
                epoch: EpochNumber::ZERO,
                view: Round::new(7),
            }
            .sign_with(&signers[0]),
            ..signed_timeout(&signers, &set, 0, 7)
        });
        let mut cross_chain: Vec<_> = all.iter().skip(1).map(|&i| timeout_at(i, 7)).collect();
        cross_chain.push(foreign.unwrap());
        assert_eq!(
            verifier.assemble_tc(&cross_chain),
            Err(CertError::MixedStatements)
        );
    }

    #[test]
    fn assembled_quorum_certificate_matches_the_signed_one() {
        let (set, signers) = fake_set(&[1, 2, 3, 4]);
        let verifier = CertVerifier::new(context(1), &set, genesis(), &FakeScheme);
        let vote_at = |index: usize, view: u64, block_id: BlockId| {
            let statement = VoteStatement {
                context: context(1),
                epoch: EpochNumber::ZERO,
                view: Round::new(view),
                block_id,
            };
            verifier
                .verify_vote(&Vote {
                    epoch: EpochNumber::ZERO,
                    view: Round::new(view),
                    block_id,
                    voter: set.validators()[index].id(),
                    signature: statement.sign_with(&signers[index]),
                })
                .unwrap()
        };
        let votes: Vec<_> = [3, 0, 2].iter().map(|&i| vote_at(i, 4, block(1))).collect();
        let expected = verifier
            .verify_qc(&qc(&signers, &[0, 2, 3], 4, block(1)))
            .unwrap();
        assert_eq!(verifier.assemble_qc(&votes), Ok(expected));

        let mut other_block = votes.clone();
        other_block[1] = vote_at(0, 4, block(2));
        assert_eq!(
            verifier.assemble_qc(&other_block),
            Err(CertError::MixedStatements)
        );
        let mut other_view = votes.clone();
        other_view[1] = vote_at(0, 5, block(1));
        assert_eq!(
            verifier.assemble_qc(&other_view),
            Err(CertError::MixedStatements)
        );
        let mut duplicated = votes.clone();
        duplicated.push(vote_at(3, 4, block(1)));
        assert!(matches!(
            verifier.assemble_qc(&duplicated),
            Err(CertError::Signers(_))
        ));
        let light: Vec<_> = set
            .validators()
            .iter()
            .enumerate()
            .filter(|(_, v)| v.voting_power().get() <= 2)
            .map(|(i, _)| vote_at(i, 4, block(1)))
            .collect();
        assert!(matches!(
            verifier.assemble_qc(&light),
            Err(CertError::BelowQuorum { power: 3, .. })
        ));
    }

    #[test]
    fn genesis_certificate_is_pinned_to_the_genesis_block() {
        let (set, signers) = fake_set(&[1, 1, 1, 1]);
        let verifier = CertVerifier::new(context(1), &set, genesis(), &FakeScheme);
        assert_eq!(
            verifier
                .verify_parent(&ParentCertificate::Genesis, &genesis())
                .map(|p| (p.view(), p.block_id())),
            Ok((Round::ZERO, genesis()))
        );
        assert_eq!(
            verifier.verify_parent(&ParentCertificate::Genesis, &block(1)),
            Err(CertError::GenesisMismatch)
        );
        let certified = ParentCertificate::Quorum(qc(&signers, &[0, 1, 2], 1, block(1)));
        assert!(verifier.verify_parent(&certified, &block(1)).is_ok());
        assert_eq!(
            verifier.verify_parent(&certified, &block(2)),
            Err(CertError::WrongBlock {
                expected: block(2),
                found: block(1)
            })
        );
    }

    #[test]
    fn votes_and_timeouts_verify_membership_and_signature() {
        let (set, signers) = fake_set(&[1, 1, 1, 1]);
        let verifier = CertVerifier::new(context(1), &set, genesis(), &FakeScheme);
        let statement = VoteStatement {
            context: context(1),
            epoch: EpochNumber::ZERO,
            view: Round::new(3),
            block_id: block(1),
        };
        let vote = Vote {
            epoch: EpochNumber::ZERO,
            view: Round::new(3),
            block_id: block(1),
            voter: set.validators()[2].id(),
            signature: statement.sign_with(&signers[2]),
        };
        assert_eq!(verifier.verify_vote(&vote).map(|v| v.index()), Ok(2));

        let impersonated = Vote {
            voter: set.validators()[1].id(),
            ..vote
        };
        assert_eq!(
            verifier.verify_vote(&impersonated),
            Err(CertError::BadSignature { index: 1 })
        );
        let stranger = ValidatorId::new(Digest::new([0x77; 32]));
        assert_eq!(
            verifier.verify_vote(&Vote {
                voter: stranger,
                ..vote
            }),
            Err(CertError::UnknownValidator(stranger))
        );
        assert_eq!(
            verifier.verify_vote(&Vote {
                view: Round::ZERO,
                ..vote
            }),
            Err(CertError::ZeroView)
        );
        assert_eq!(
            verifier.verify_vote(&Vote {
                epoch: EpochNumber::new(1),
                ..vote
            }),
            Err(CertError::WrongEpoch {
                expected: EpochNumber::ZERO,
                found: EpochNumber::new(1)
            })
        );

        let timeout = Timeout {
            epoch: EpochNumber::ZERO,
            view: Round::new(3),
            sender: set.validators()[0].id(),
            signature: TimeoutStatement {
                context: context(1),
                epoch: EpochNumber::ZERO,
                view: Round::new(3),
            }
            .sign_with(&signers[0]),
        };
        assert_eq!(verifier.verify_timeout(&timeout).map(|t| t.index()), Ok(0));
        let replayed_vote_sig = Timeout {
            signature: vote.signature,
            sender: vote.voter,
            ..timeout
        };
        assert_eq!(
            verifier.verify_timeout(&replayed_vote_sig),
            Err(CertError::BadSignature { index: 2 })
        );
    }

    proptest::proptest! {
        #[test]
        fn qc_verifies_exactly_when_signers_hold_quorum(
            powers in proptest::collection::vec(1u64..=100, 1..=10),
            mask: u16,
        ) {
            let (set, signers) = fake_set(&powers);
            let verifier = CertVerifier::new(context(1), &set, genesis(), &FakeScheme);
            let indices: Vec<usize> = (0..set.len()).filter(|i| mask & (1 << i) != 0).collect();
            let power: u128 = indices
                .iter()
                .map(|&i| u128::from(set.validators()[i].voting_power().get()))
                .sum();
            let result = verifier.verify_qc(&qc(&signers, &indices, 1, block(1)));
            if power >= set.quorum() {
                proptest::prop_assert_eq!(result.map(|v| v.power()), Ok(power));
            } else {
                proptest::prop_assert_eq!(
                    result,
                    Err(CertError::BelowQuorum { power, quorum: set.quorum() })
                );
            }
        }
    }

    #[test]
    fn codec_round_trips_and_rejects_unknown_tags() {
        let (_, signers) = fake_set(&[1, 1, 1, 1]);
        let certificate = qc(&signers, &[0, 2, 3], 9, block(4));
        let bytes = certificate.to_canonical_bytes();
        assert_eq!(bytes.len(), 8 + 8 + 32 + 16 + 1 + 3 * 64);
        assert_eq!(
            decode_exact::<QuorumCertificate>(&bytes, LIMITS),
            Ok(certificate.clone())
        );

        let mut bad_tag = bytes.clone();
        bad_tag[64] = 1;
        assert_eq!(
            decode_exact::<QuorumCertificate>(&bad_tag, LIMITS),
            Err(DecodeError::InvalidTag {
                type_name: "CertificateProof",
                tag: 1
            })
        );
        assert!(decode_exact::<QuorumCertificate>(&bytes[..bytes.len() - 1], LIMITS).is_err());

        let parent = ParentCertificate::Quorum(certificate);
        assert_eq!(
            decode_exact::<ParentCertificate>(&parent.to_canonical_bytes(), LIMITS),
            Ok(parent)
        );
        assert_eq!(
            decode_exact::<ParentCertificate>(&[0], LIMITS),
            Ok(ParentCertificate::Genesis)
        );
        // D-166: tag 2 is an epoch start, for an epoch above 0.
        let start = ParentCertificate::EpochStart(EpochNumber::new(3));
        let bytes = start.to_canonical_bytes();
        assert_eq!(bytes, [2, 0, 0, 0, 0, 0, 0, 0, 3]);
        assert_eq!(decode_exact::<ParentCertificate>(&bytes, LIMITS), Ok(start));
        assert!(decode_exact::<ParentCertificate>(&[2], LIMITS).is_err());
        assert!(decode_exact::<ParentCertificate>(&[2, 0, 0, 0, 0, 0, 0, 0, 0], LIMITS).is_err());
        assert_eq!(
            decode_exact::<ParentCertificate>(&[3], LIMITS),
            Err(DecodeError::InvalidTag {
                type_name: "ParentCertificate",
                tag: 3
            })
        );

        let timeout = tc(&signers, &[1, 2, 3], 2);
        assert_eq!(
            decode_exact::<TimeoutCertificate>(&timeout.to_canonical_bytes(), LIMITS),
            Ok(timeout)
        );
    }
}
