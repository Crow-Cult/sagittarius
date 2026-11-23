//! Block headers, block IDs, genesis, and block validation.

use std::fmt;

use crate::cert::{CertError, CertVerifier, ParentCertificate, VerifiedParent, VerifiedQc};
use crate::codec::{Decode, DecodeError, Encode, Reader};
use crate::context::ProtocolContext;
use crate::domain::Domain;
use crate::params::{DecodeWith, ProtocolLimits, Wire};
use crate::payload::{InlinePayload, Payload, PayloadError};
use crate::primitives::{
    BlockId, Digest, EpochNumber, Height, Millis, PayloadHash, Round, ValidatorId,
};
use crate::scheme::{Hasher, Verifier};

/// How far ahead of a validator's own clock a block's timestamp may be for it
/// to vote for the block (D-138): a protocol constant, not a genesis value.
pub const MAX_CLOCK_AHEAD: Millis = Millis::new(500);

/// `parent_id ‖ height ‖ round ‖ epoch ‖ [timestamp] ‖ proposer ‖
/// payload_hash ‖ justify`. The timestamp is present from protocol version 2
/// (D-154) and absent before it; [`BlockValidator`] refuses a header whose
/// timestamp does not match its chain's version, so each version has one
/// encoding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockHeader {
    pub parent_id: BlockId,
    pub height: Height,
    pub round: Round,
    pub epoch: EpochNumber,
    /// The proposer's time (D-138); `Some` exactly from version 2.
    pub timestamp: Option<Millis>,
    pub proposer: ValidatorId,
    pub payload_hash: PayloadHash,
    /// Certificate for the parent block.
    pub justify: ParentCertificate,
}

impl BlockHeader {
    pub fn id(&self, hasher: &impl Hasher, context: &ProtocolContext) -> BlockId {
        let mut preimage = context.to_canonical_bytes();
        self.encode(&mut preimage);
        BlockId::new(hasher.digest(Domain::BlockId, &preimage))
    }
}

impl Encode for BlockHeader {
    fn encode(&self, out: &mut Vec<u8>) {
        self.parent_id.encode(out);
        self.height.encode(out);
        self.round.encode(out);
        self.epoch.encode(out);
        if let Some(timestamp) = self.timestamp {
            timestamp.encode(out);
        }
        self.proposer.encode(out);
        self.payload_hash.encode(out);
        self.justify.encode(out);
    }
}

impl DecodeWith for BlockHeader {
    fn decode_with(reader: &mut Reader<'_>, wire: &Wire) -> Result<Self, DecodeError> {
        Ok(Self {
            parent_id: BlockId::decode(reader)?,
            height: Height::decode(reader)?,
            round: Round::decode(reader)?,
            epoch: EpochNumber::decode(reader)?,
            timestamp: if wire.is_v2() {
                Some(Millis::decode(reader)?)
            } else {
                None
            },
            proposer: ValidatorId::decode(reader)?,
            payload_hash: PayloadHash::decode(reader)?,
            justify: ParentCertificate::decode_with(reader, wire)?,
        })
    }
}

/// `header ‖ payload`, as carried by sync responses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub header: BlockHeader,
    pub payload: Payload,
}

impl Encode for Block {
    fn encode(&self, out: &mut Vec<u8>) {
        self.header.encode(out);
        self.payload.encode(out);
    }
}

impl DecodeWith for Block {
    fn decode_with(reader: &mut Reader<'_>, wire: &Wire) -> Result<Self, DecodeError> {
        Ok(Self {
            header: BlockHeader::decode_with(reader, wire)?,
            payload: Payload::decode_with(reader, wire)?,
        })
    }
}

/// The genesis header: zero parent and proposer, height, round, and epoch 0,
/// timestamp 0 from version 2, the empty payload, and the genesis certificate.
pub fn genesis_header(hasher: &impl Hasher, context: &ProtocolContext) -> BlockHeader {
    BlockHeader {
        parent_id: BlockId::new(Digest::new([0; 32])),
        height: Height::ZERO,
        round: Round::ZERO,
        epoch: EpochNumber::ZERO,
        timestamp: context.is_v2().then_some(Millis::ZERO),
        proposer: ValidatorId::new(Digest::new([0; 32])),
        payload_hash: Payload::default().hash(hasher),
        justify: ParentCertificate::Genesis,
    }
}

pub fn genesis_id(hasher: &impl Hasher, context: &ProtocolContext) -> BlockId {
    genesis_header(hasher, context).id(hasher, context)
}

/// The facts about an already-accepted parent that its child must agree with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParentRef {
    pub id: BlockId,
    pub height: Height,
    pub round: Round,
    /// The parent's timestamp; zero for genesis and before version 2, where
    /// it is never compared.
    pub timestamp: Millis,
}

impl ParentRef {
    pub fn genesis(genesis_id: BlockId) -> Self {
        Self {
            id: genesis_id,
            height: Height::ZERO,
            round: Round::ZERO,
            timestamp: Millis::ZERO,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BlockError {
    WrongEpoch {
        expected: EpochNumber,
        found: EpochNumber,
    },
    UnknownProposer(ValidatorId),
    WrongParent {
        expected: BlockId,
        found: BlockId,
    },
    WrongHeight {
        expected: Height,
        found: Height,
    },
    Justify(CertError),
    /// The justify certifies the parent from a different view than the
    /// parent's round.
    JustifyViewMismatch {
        parent_round: Round,
        justify_view: Round,
    },
    RoundNotAboveJustify {
        round: Round,
        justify_view: Round,
    },
    /// A block of the epoch above its boundary height with transactions
    /// (D-151 B1: suffix blocks are empty).
    SuffixPayload {
        height: Height,
        boundary: Height,
    },
    /// A timestamp before version 2, or none from it (D-154).
    TimestampPresence {
        protocol_version: u16,
    },
    /// The timestamp does not exceed the parent's (D-138).
    TimestampNotAboveParent {
        timestamp: Millis,
        parent: Millis,
    },
    Payload(PayloadError),
    PayloadHashMismatch {
        header: PayloadHash,
        computed: PayloadHash,
    },
}

impl fmt::Display for BlockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongEpoch { expected, found } => {
                write!(f, "block epoch {found}, expected {expected}")
            }
            Self::UnknownProposer(id) => write!(f, "proposer {id} is not a validator"),
            Self::WrongParent { expected, found } => {
                write!(f, "parent {found}, expected {expected}")
            }
            Self::WrongHeight { expected, found } => {
                write!(f, "height {found}, expected {expected}")
            }
            Self::Justify(e) => write!(f, "justify: {e}"),
            Self::JustifyViewMismatch {
                parent_round,
                justify_view,
            } => write!(
                f,
                "justify view {justify_view} differs from parent round {parent_round}"
            ),
            Self::RoundNotAboveJustify {
                round,
                justify_view,
            } => write!(f, "round {round} is not above justify view {justify_view}"),
            Self::SuffixPayload { height, boundary } => write!(
                f,
                "block at {height} above the epoch boundary {boundary} has a payload"
            ),
            Self::TimestampPresence { protocol_version } => write!(
                f,
                "timestamp presence does not match protocol version {protocol_version}"
            ),
            Self::TimestampNotAboveParent { timestamp, parent } => write!(
                f,
                "timestamp {timestamp} ms is not above the parent's {parent} ms"
            ),
            Self::Payload(e) => write!(f, "payload: {e}"),
            Self::PayloadHashMismatch { header, computed } => {
                write!(f, "payload hash {computed} differs from header {header}")
            }
        }
    }
}

impl std::error::Error for BlockError {}

/// Why [`BlockValidator::validate_anchored`] refused a chain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AnchorError {
    Empty,
    /// Block `index` breaks a block rule, including the link to the block
    /// before it.
    Block {
        index: usize,
        error: BlockError,
    },
    /// The anchor is from another context or epoch, or does not certify the
    /// last block in its round.
    Anchor {
        last: BlockId,
        round: Round,
    },
}

impl fmt::Display for AnchorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "no blocks to anchor"),
            Self::Block { index, error } => write!(f, "block {index}: {error}"),
            Self::Anchor { last, round } => {
                write!(f, "anchor does not certify {last} in round {round}")
            }
        }
    }
}

impl std::error::Error for AnchorError {}

/// A block whose header, justify, and payload satisfy the block validity rules
/// against its parent. Leader and signature checks belong to the proposal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidatedBlock {
    id: BlockId,
    header: BlockHeader,
    payload: InlinePayload,
    justify: VerifiedParent,
}

impl ValidatedBlock {
    pub fn id(&self) -> BlockId {
        self.id
    }

    pub fn header(&self) -> &BlockHeader {
        &self.header
    }

    pub fn payload(&self) -> &InlinePayload {
        &self.payload
    }

    pub fn justify(&self) -> &VerifiedParent {
        &self.justify
    }

    pub fn height(&self) -> Height {
        self.header.height
    }

    pub fn round(&self) -> Round {
        self.header.round
    }

    pub fn as_parent(&self) -> ParentRef {
        ParentRef {
            id: self.id,
            height: self.header.height,
            round: self.header.round,
            timestamp: self.header.timestamp.unwrap_or(Millis::ZERO),
        }
    }

    /// The proposer's time, from version 2.
    pub fn timestamp(&self) -> Option<Millis> {
        self.header.timestamp
    }

    pub fn to_block(&self) -> Block {
        Block {
            header: self.header.clone(),
            payload: self.payload.payload().clone(),
        }
    }
}

/// Owns its certificate verifier and hasher (D-165).
#[derive(Clone, Debug)]
pub struct BlockValidator<H, V> {
    certs: CertVerifier<V>,
    hasher: H,
    wire: Wire,
}

impl<H: Hasher, V: Verifier> BlockValidator<H, V> {
    /// `wire.protocol_version` must be the context's.
    pub fn new(certs: CertVerifier<V>, hasher: &H, wire: Wire) -> Self {
        debug_assert_eq!(wire.protocol_version, certs.context().protocol_version());
        Self {
            certs,
            hasher: hasher.clone(),
            wire,
        }
    }

    pub fn certs(&self) -> &CertVerifier<V> {
        &self.certs
    }

    /// The validator of the epoch `set` runs, rooted at `root` (D-165).
    #[must_use]
    pub fn for_epoch(&self, set: &crate::validator::ValidatorSet, root: BlockId) -> Self {
        Self {
            certs: self.certs.for_epoch(set, root),
            hasher: self.hasher.clone(),
            wire: self.wire,
        }
    }

    /// The last height of this validator's epoch, `H_e = (e + 1) · L`, on a
    /// version 2 chain (D-150).
    pub fn boundary(&self) -> Option<Height> {
        let length = self.wire.epoch_length.filter(|_| self.wire.is_v2())?;
        let next = self.certs.set().epoch().get().checked_add(1)?;
        next.checked_mul(length).map(Height::new)
    }

    pub fn hasher(&self) -> &H {
        &self.hasher
    }

    pub fn limits(&self) -> &ProtocolLimits {
        &self.wire.limits
    }

    /// The decoding parameters of this validator's chain.
    pub fn wire(&self) -> Wire {
        self.wire
    }

    pub fn block_id(&self, header: &BlockHeader) -> BlockId {
        header.id(&self.hasher, self.certs.context())
    }

    /// Checks, in order: epoch, proposer membership, parent link, height, the
    /// justify certificate, `justify.view == parent.round`,
    /// `round > justify.view`, the timestamp (present exactly from version 2,
    /// and above the parent's), an empty payload above the epoch's boundary
    /// (D-151 B1), payload limits, and payload hash.
    pub fn validate_block(
        &self,
        block: Block,
        parent: &ParentRef,
    ) -> Result<ValidatedBlock, BlockError> {
        self.validate_with(block, parent, |cert, parent_id| {
            self.certs.verify_parent(cert, parent_id)
        })
    }

    /// Validates consecutive blocks, in ascending height, whose last block
    /// `anchor` certifies (D-80): bytes read back from storage.
    ///
    /// Each block passes every rule of [`Self::validate_block`] against the
    /// block before it, except that `justify` signatures are not checked: the
    /// anchor's signatures were, and each block's ID covers its parent's ID and
    /// its `justify`, so the whole chain is the one an honest quorum validated
    /// before certifying its last block. The first block's parent is taken
    /// from its own header; callers compare `parent_id` with what they hold.
    /// The first block's timestamp is therefore not compared with its parent's;
    /// the quorum behind the anchor compared it.
    pub fn validate_anchored(
        &self,
        blocks: Vec<Block>,
        anchor: &VerifiedQc,
    ) -> Result<Vec<ValidatedBlock>, AnchorError> {
        let first = blocks.first().ok_or(AnchorError::Empty)?;
        let mut parent = ParentRef {
            id: first.header.parent_id,
            height: Height::new(first.header.height.get().saturating_sub(1)),
            round: first.header.justify.view(),
            timestamp: Millis::ZERO,
        };
        let mut out = Vec::with_capacity(blocks.len());
        for (index, block) in blocks.into_iter().enumerate() {
            let block = self
                .validate_with(block, &parent, |cert, parent_id| {
                    self.certs.vouch_parent(cert, parent_id)
                })
                .map_err(|error| AnchorError::Block { index, error })?;
            parent = block.as_parent();
            out.push(block);
        }
        let last = parent;
        if *anchor.context() != *self.certs.context()
            || anchor.epoch() != self.certs.set().epoch()
            || anchor.block_id() != last.id
            || anchor.view() != last.round
        {
            return Err(AnchorError::Anchor {
                last: last.id,
                round: last.round,
            });
        }
        Ok(out)
    }

    fn validate_with(
        &self,
        block: Block,
        parent: &ParentRef,
        justify: impl FnOnce(&ParentCertificate, &BlockId) -> Result<VerifiedParent, CertError>,
    ) -> Result<ValidatedBlock, BlockError> {
        let Block { header, payload } = block;
        let set = self.certs.set();
        if header.epoch != set.epoch() {
            return Err(BlockError::WrongEpoch {
                expected: set.epoch(),
                found: header.epoch,
            });
        }
        if set.index_of(&header.proposer).is_none() {
            return Err(BlockError::UnknownProposer(header.proposer));
        }
        if header.parent_id != parent.id {
            return Err(BlockError::WrongParent {
                expected: parent.id,
                found: header.parent_id,
            });
        }
        let expected_height = parent
            .height
            .checked_next()
            .ok_or(BlockError::WrongHeight {
                expected: parent.height,
                found: header.height,
            })?;
        if header.height != expected_height {
            return Err(BlockError::WrongHeight {
                expected: expected_height,
                found: header.height,
            });
        }
        let justify = justify(&header.justify, &parent.id).map_err(BlockError::Justify)?;
        if justify.view() != parent.round {
            return Err(BlockError::JustifyViewMismatch {
                parent_round: parent.round,
                justify_view: justify.view(),
            });
        }
        if header.round <= justify.view() {
            return Err(BlockError::RoundNotAboveJustify {
                round: header.round,
                justify_view: justify.view(),
            });
        }
        let v2 = self.certs.context().is_v2();
        match header.timestamp {
            Some(timestamp) if v2 => {
                if timestamp <= parent.timestamp {
                    return Err(BlockError::TimestampNotAboveParent {
                        timestamp,
                        parent: parent.timestamp,
                    });
                }
            }
            None if !v2 => {}
            _ => {
                return Err(BlockError::TimestampPresence {
                    protocol_version: self.certs.context().protocol_version(),
                });
            }
        }
        if let Some(boundary) = self.boundary()
            && header.height > boundary
            && !payload.transactions.is_empty()
        {
            return Err(BlockError::SuffixPayload {
                height: header.height,
                boundary,
            });
        }
        let payload = payload
            .validate(&self.wire.limits)
            .map_err(BlockError::Payload)?;
        let computed = payload.payload().hash(&self.hasher);
        if computed != header.payload_hash {
            return Err(BlockError::PayloadHashMismatch {
                header: header.payload_hash,
                computed,
            });
        }
        Ok(ValidatedBlock {
            id: self.block_id(&header),
            header,
            payload,
            justify,
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::bitmap::SignerBitmap;
    use crate::cert::{CertificateProof, QuorumCertificate};
    use crate::params::decode_exact_with;
    use crate::statement::{Statement, VoteStatement};
    use crate::test_scheme::{FakeHasher, FakeScheme, FakeSigner, context, fake_set};
    use crate::validator::ValidatorSet;

    pub(crate) fn certify(
        set: &ValidatorSet,
        signers: &[FakeSigner],
        view: Round,
        block_id: BlockId,
    ) -> QuorumCertificate {
        let statement = VoteStatement {
            context: context(1),
            epoch: EpochNumber::ZERO,
            view,
            block_id,
        };
        let all = 0..set.len();
        QuorumCertificate {
            epoch: EpochNumber::ZERO,
            view,
            block_id,
            signers: SignerBitmap::from_indices(all.clone(), set.len()).unwrap(),
            proof: CertificateProof::Individual(
                all.map(|i| statement.sign_with(&signers[i])).collect(),
            ),
        }
    }

    pub(crate) fn child(
        set: &ValidatorSet,
        parent: &ParentRef,
        justify: ParentCertificate,
        round: u64,
        payload: Payload,
    ) -> Block {
        Block {
            header: BlockHeader {
                parent_id: parent.id,
                height: parent.height.checked_next().unwrap(),
                round: Round::new(round),
                epoch: EpochNumber::ZERO,
                timestamp: None,
                proposer: set.validators()[0].id(),
                payload_hash: payload.hash(&FakeHasher),
                justify,
            },
            payload,
        }
    }

    struct Chain {
        set: ValidatorSet,
        signers: Vec<FakeSigner>,
        genesis: ParentRef,
    }

    impl Chain {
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
    }

    fn payload() -> Payload {
        Payload::new(vec![b"tx".to_vec()])
    }

    #[test]
    fn genesis_header_layout() {
        let header = genesis_header(&FakeHasher, &context(1));
        let bytes = header.to_canonical_bytes();
        assert_eq!(bytes.len(), 32 + 8 + 8 + 8 + 32 + 32 + 1);
        assert_eq!(bytes[..88], [0; 88]);
        assert_eq!(*bytes.last().unwrap(), 0);
        assert_ne!(
            genesis_id(&FakeHasher, &context(1)),
            genesis_id(&FakeHasher, &context(2))
        );
    }

    #[test]
    fn accepts_child_of_genesis_and_grandchild() {
        let chain = Chain::new();
        let v = chain.validator();
        let b1 = child(
            &chain.set,
            &chain.genesis,
            ParentCertificate::Genesis,
            1,
            payload(),
        );
        let b1 = v.validate_block(b1, &chain.genesis).unwrap();
        assert_eq!(b1.justify().view(), Round::ZERO);
        assert_eq!(b1.id(), v.block_id(b1.header()));

        let qc1 = certify(&chain.set, &chain.signers, Round::new(1), b1.id());
        let b2 = child(
            &chain.set,
            &b1.as_parent(),
            ParentCertificate::Quorum(qc1),
            3,
            payload(),
        );
        let b2 = v.validate_block(b2, &b1.as_parent()).unwrap();
        assert_eq!(b2.height(), Height::new(2));
        assert_eq!(b2.justify().block_id(), b1.id());
    }

    #[test]
    fn rejects_each_validity_rule() {
        let chain = Chain::new();
        let v = chain.validator();
        let good = child(
            &chain.set,
            &chain.genesis,
            ParentCertificate::Genesis,
            1,
            payload(),
        );
        let check = |edit: &dyn Fn(&mut Block)| {
            let mut block = good.clone();
            edit(&mut block);
            v.validate_block(block, &chain.genesis).unwrap_err()
        };

        assert!(matches!(
            check(&|b| b.header.epoch = EpochNumber::new(1)),
            BlockError::WrongEpoch { .. }
        ));
        let stranger = ValidatorId::new(Digest::new([0x55; 32]));
        assert_eq!(
            check(&|b| b.header.proposer = stranger),
            BlockError::UnknownProposer(stranger)
        );
        assert!(matches!(
            check(&|b| b.header.parent_id = BlockId::new(Digest::new([1; 32]))),
            BlockError::WrongParent { .. }
        ));
        assert_eq!(
            check(&|b| b.header.height = Height::new(2)),
            BlockError::WrongHeight {
                expected: Height::new(1),
                found: Height::new(2)
            }
        );
        assert_eq!(
            check(&|b| b.header.round = Round::ZERO),
            BlockError::RoundNotAboveJustify {
                round: Round::ZERO,
                justify_view: Round::ZERO
            }
        );
        assert!(matches!(
            check(&|b| b.payload.transactions.push(vec![1])),
            BlockError::PayloadHashMismatch { .. }
        ));
        let oversized = Payload::new(vec![vec![0; 64 * 1024 + 1]]);
        assert!(matches!(
            check(&|b| {
                b.header.payload_hash = oversized.hash(&FakeHasher);
                b.payload = oversized.clone();
            }),
            BlockError::Payload(PayloadError::TransactionTooLarge { .. })
        ));
    }

    #[test]
    fn justify_must_certify_the_parent_in_its_round() {
        let chain = Chain::new();
        let v = chain.validator();
        let b1 = child(
            &chain.set,
            &chain.genesis,
            ParentCertificate::Genesis,
            2,
            payload(),
        );
        let b1 = v.validate_block(b1, &chain.genesis).unwrap();
        let parent = b1.as_parent();

        // Genesis certificate on a non-genesis parent.
        let forged = child(
            &chain.set,
            &parent,
            ParentCertificate::Genesis,
            3,
            payload(),
        );
        assert_eq!(
            v.validate_block(forged, &parent),
            Err(BlockError::Justify(CertError::GenesisMismatch))
        );
        // QC for the parent, but from a view other than its round.
        let stale = certify(&chain.set, &chain.signers, Round::new(1), b1.id());
        let block = child(
            &chain.set,
            &parent,
            ParentCertificate::Quorum(stale),
            3,
            payload(),
        );
        assert_eq!(
            v.validate_block(block, &parent),
            Err(BlockError::JustifyViewMismatch {
                parent_round: Round::new(2),
                justify_view: Round::new(1)
            })
        );
        // Round must exceed the justify view.
        let qc = certify(&chain.set, &chain.signers, Round::new(2), b1.id());
        let block = child(
            &chain.set,
            &parent,
            ParentCertificate::Quorum(qc),
            2,
            payload(),
        );
        assert!(matches!(
            v.validate_block(block, &parent),
            Err(BlockError::RoundNotAboveJustify { .. })
        ));
    }

    /// Blocks at rounds 1, 2, 3 on genesis, each justified by a full QC for
    /// its parent; `bad_sig` breaks one signature in block 2's justify.
    fn anchored_chain(chain: &Chain, bad_sig: bool) -> (Vec<Block>, QuorumCertificate) {
        let v = chain.validator();
        let mut parent = chain.genesis;
        let mut justify = ParentCertificate::Genesis;
        let mut blocks = Vec::new();
        for round in 1..=3 {
            if bad_sig
                && round == 2
                && let ParentCertificate::Quorum(qc) = &mut justify
            {
                let CertificateProof::Individual(sigs) = &mut qc.proof;
                sigs[0] = crate::primitives::SignatureBytes::new([0; 64]);
            }
            let block = child(&chain.set, &parent, justify, round, payload());
            let id = v.block_id(&block.header);
            parent = ParentRef {
                id,
                height: block.header.height,
                round: block.header.round,
                timestamp: Millis::ZERO,
            };
            justify = ParentCertificate::Quorum(certify(
                &chain.set,
                &chain.signers,
                Round::new(round),
                id,
            ));
            blocks.push(block);
        }
        let ParentCertificate::Quorum(anchor) = justify else {
            unreachable!()
        };
        (blocks, anchor)
    }

    #[test]
    fn an_anchored_chain_validates_like_one_block_at_a_time() {
        let chain = Chain::new();
        let v = chain.validator();
        let (blocks, anchor) = anchored_chain(&chain, false);
        let anchor = v.certs().verify_qc(&anchor).unwrap();
        let anchored = v.validate_anchored(blocks.clone(), &anchor).unwrap();
        let mut parent = chain.genesis;
        for (block, got) in blocks.into_iter().zip(&anchored) {
            let one = v.validate_block(block, &parent).unwrap();
            assert_eq!(&one, got);
            parent = one.as_parent();
        }
        // A suffix anchors on its own: the first parent comes from the header.
        let suffix: Vec<Block> = anchored[1..].iter().map(ValidatedBlock::to_block).collect();
        assert_eq!(v.validate_anchored(suffix, &anchor).unwrap(), anchored[1..]);
    }

    #[test]
    fn an_anchored_chain_must_link_and_end_at_its_anchor() {
        let chain = Chain::new();
        let v = chain.validator();
        let (blocks, qc) = anchored_chain(&chain, false);
        let anchor = v.certs().verify_qc(&qc).unwrap();
        let check = |edit: &dyn Fn(&mut Vec<Block>)| {
            let mut b = blocks.clone();
            edit(&mut b);
            v.validate_anchored(b, &anchor).unwrap_err()
        };
        assert_eq!(check(&Vec::clear), AnchorError::Empty);
        // Any change to an earlier block changes its ID, so the link breaks.
        let stranger = chain.set.validators()[1].id();
        assert!(matches!(
            check(&|b| b[0].header.proposer = stranger),
            AnchorError::Block {
                index: 1,
                error: BlockError::WrongParent { .. }
            }
        ));
        assert!(matches!(
            check(&|b| b[1].payload.transactions.push(vec![1])),
            AnchorError::Block {
                index: 1,
                error: BlockError::PayloadHashMismatch { .. }
            }
        ));
        // A gap, and a last block the anchor does not certify.
        assert!(matches!(
            check(&|b| {
                b.remove(1);
            }),
            AnchorError::Block { index: 1, .. }
        ));
        assert!(matches!(
            check(&|b| b[2].header.proposer = stranger),
            AnchorError::Anchor { .. }
        ));
        assert!(matches!(
            check(&|b| {
                b.pop();
            }),
            AnchorError::Anchor { .. }
        ));
        // The anchor must certify the last block in its own round.
        let late = certify(&chain.set, &chain.signers, Round::new(4), qc.block_id);
        let late = v.certs().verify_qc(&late).unwrap();
        assert!(matches!(
            v.validate_anchored(blocks.clone(), &late),
            Err(AnchorError::Anchor { .. })
        ));
        // A justify below quorum is refused without signatures.
        assert!(matches!(
            check(&|b| {
                if let ParentCertificate::Quorum(qc) = &mut b[2].header.justify {
                    qc.signers = SignerBitmap::from_indices([0], 4).unwrap();
                    qc.proof =
                        CertificateProof::Individual(vec![crate::primitives::SignatureBytes::new(
                            [0; 64],
                        )]);
                }
            }),
            AnchorError::Block {
                index: 2,
                error: BlockError::Justify(CertError::BelowQuorum { .. })
            }
        ));
    }

    /// The trust model of D-80: signatures inside an anchored chain are
    /// vouched for by the anchor, not checked again.
    #[test]
    fn the_anchor_vouches_for_the_certificates_below_it() {
        let chain = Chain::new();
        let v = chain.validator();
        let (blocks, anchor) = anchored_chain(&chain, true);
        let anchor = v.certs().verify_qc(&anchor).unwrap();
        let b1 = v.validate_block(blocks[0].clone(), &chain.genesis).unwrap();
        assert!(matches!(
            v.validate_block(blocks[1].clone(), &b1.as_parent()),
            Err(BlockError::Justify(CertError::BadSignature { index: 0 }))
        ));
        assert_eq!(v.validate_anchored(blocks, &anchor).unwrap().len(), 3);
    }

    #[test]
    fn block_codec_round_trips_under_limits() {
        let chain = Chain::new();
        let block = child(
            &chain.set,
            &chain.genesis,
            ParentCertificate::Genesis,
            1,
            payload(),
        );
        let bytes = block.to_canonical_bytes();
        assert_eq!(
            decode_exact_with::<Block>(&bytes, &Wire::DEFAULT),
            Ok(block.clone())
        );
        let tight = ProtocolLimits {
            max_tx_bytes: 1,
            ..ProtocolLimits::DEFAULT
        };
        assert!(decode_exact_with::<Block>(&bytes, &Wire::new(0, tight)).is_err());
        assert!(
            decode_exact_with::<BlockHeader>(&block.header.to_canonical_bytes(), &Wire::DEFAULT)
                .is_ok()
        );
    }
}
