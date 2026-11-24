//! State certificates (D-127 to D-129) and certified checkpoint sync (D-130).
//!
//! ```text
//! StateStatement   = context ‖ epoch u64 ‖ height u64 ‖ block_id [32] ‖ commitment u8 ‖ state_root [32]
//! signature        = Ed25519(BLAKE3(StateSignature domain, StateStatement))
//! StateVote        = epoch ‖ height ‖ block_id ‖ commitment ‖ state_root ‖ voter [32] ‖ signature [64]
//! StateCertificate = epoch ‖ height ‖ block_id ‖ commitment ‖ state_root ‖ signers ‖ proof
//! SnapshotRequest  = request_id u64 ‖ above u64 ‖ epoch u64 (version 2)
//! SnapshotResponse = request_id u64 ‖ Option<SnapshotOffer>
//! SnapshotOffer    = StateCertificate ‖ snapshot Bytes ‖ Vec<Block> ‖ tip_qc QuorumCertificate
//!                    ‖ epochs Vec<EpochLink> (version 2)
//!                    ‖ tree_certificate StateCertificate (version 3)
//! EpochLink        = StateCertificate (at a boundary) ‖ next validators Vec<ValidatorEntry>
//! ```
//!
//! Heights divisible by [`CERTIFY_EVERY`] are certified. A certificate is
//! the QC proof format over a [`StateStatement`]: signatures from a quorum
//! of stake, in ascending index order. Commitment 1 is the `LtHash16` state
//! root (D-99); a later commitment can change what the root means without
//! touching certificates already issued. From protocol version 3 every
//! certified height has a second certificate, under commitment 2, the state
//! tree's root (D-202, D-203); its claim is encoded the same way, the next
//! set's hash included at a boundary.

use crate::bitmap::SignerBitmap;
use crate::block::Block;
use crate::cert::{CertError, CertVerifier, CertificateProof, QuorumCertificate};
use crate::codec::{Decode, DecodeError, Encode, Reader};
use crate::context::ProtocolContext;
use crate::domain::Domain;
use crate::params::{DecodeWith, Wire, bounded_len};
use crate::primitives::{
    BlockId, Digest, EpochNumber, Height, RequestId, SignatureBytes, ValidatorId,
};
use crate::scheme::{Signer, Verifier};
use crate::statement::Statement;

/// Heights divisible by this are certified (D-128).
pub const CERTIFY_EVERY: u64 = 10;
/// Commitment version 1: the `LtHash16` state root (D-129).
pub const COMMITMENT_LTHASH: u8 = 1;
/// Commitment version 2: the state tree's root (D-202), certified from
/// protocol version 3 (D-203).
pub const COMMITMENT_TREE: u8 = 2;

/// The commitments a chain certifies at every certified height, in order:
/// commitment 1, and from version 3 commitment 2 (D-203).
pub fn commitments(context: &ProtocolContext) -> &'static [u8] {
    if context.is_v3() {
        &[COMMITMENT_LTHASH, COMMITMENT_TREE]
    } else {
        &[COMMITMENT_LTHASH]
    }
}
/// The largest executor snapshot one offer carries (D-130).
pub const MAX_SNAPSHOT_BYTES: u64 = 128 << 20;

/// Epoch links one checkpoint offer may carry (D-171): an asker more epochs
/// behind syncs from genesis or a trusted checkpoint.
pub const MAX_EPOCH_LINKS: usize = 1_024;

/// Whether `height` is certified (D-128).
pub const fn is_certified_height(height: Height) -> bool {
    height.get() > 0 && height.get().is_multiple_of(CERTIFY_EVERY)
}

/// What a state vote and a state certificate sign: `height ‖ block_id ‖
/// commitment ‖ state_root`, then at an epoch's boundary height (version 2)
/// `‖ next_set_hash`, the hash of the set that runs the next epoch (D-152).
/// Whether the hash is there follows from the height (D-159), so each claim
/// has one encoding; [`Self::fits`] checks a locally built claim.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StateClaim {
    pub height: Height,
    pub block_id: BlockId,
    pub commitment: u8,
    pub state_root: Digest,
    pub next_set_hash: Option<Digest>,
}

impl StateClaim {
    /// Whether the next set's hash is present exactly at a boundary height.
    pub fn fits(&self, wire: &Wire) -> bool {
        self.next_set_hash.is_some() == wire.is_boundary(self.height)
    }
}

impl Encode for StateClaim {
    fn encode(&self, out: &mut Vec<u8>) {
        self.height.encode(out);
        self.block_id.encode(out);
        self.commitment.encode(out);
        self.state_root.encode(out);
        if let Some(hash) = &self.next_set_hash {
            hash.encode(out);
        }
    }
}

impl DecodeWith for StateClaim {
    fn decode_with(reader: &mut Reader<'_>, wire: &Wire) -> Result<Self, DecodeError> {
        let height = Height::decode(reader)?;
        Ok(Self {
            height,
            block_id: BlockId::decode(reader)?,
            commitment: u8::decode(reader)?,
            state_root: Digest::decode(reader)?,
            next_set_hash: if wire.is_boundary(height) {
                Some(Digest::decode(reader)?)
            } else {
                None
            },
        })
    }
}

/// `context ‖ epoch ‖ claim`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StateStatement {
    pub context: ProtocolContext,
    pub epoch: EpochNumber,
    pub claim: StateClaim,
}

impl Encode for StateStatement {
    fn encode(&self, out: &mut Vec<u8>) {
        self.context.encode(out);
        self.epoch.encode(out);
        self.claim.encode(out);
    }
}

impl Statement for StateStatement {
    const DOMAIN: Domain = Domain::StateSignature;
}

/// One validator's signed state root.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StateVote {
    pub epoch: EpochNumber,
    pub claim: StateClaim,
    pub voter: ValidatorId,
    pub signature: SignatureBytes,
}

impl StateVote {
    /// `voter`'s vote for `claim`, signed with `signer`.
    pub fn sign(
        signer: &impl Signer,
        context: ProtocolContext,
        epoch: EpochNumber,
        claim: StateClaim,
        voter: ValidatorId,
    ) -> Self {
        let statement = StateStatement {
            context,
            epoch,
            claim,
        };
        Self {
            epoch,
            claim,
            voter,
            signature: statement.sign_with(signer),
        }
    }
}

impl Encode for StateVote {
    fn encode(&self, out: &mut Vec<u8>) {
        self.epoch.encode(out);
        self.claim.encode(out);
        self.voter.encode(out);
        self.signature.encode(out);
    }
}

impl DecodeWith for StateVote {
    fn decode_with(reader: &mut Reader<'_>, wire: &Wire) -> Result<Self, DecodeError> {
        Ok(Self {
            epoch: EpochNumber::decode(reader)?,
            claim: StateClaim::decode_with(reader, wire)?,
            voter: ValidatorId::decode(reader)?,
            signature: SignatureBytes::decode(reader)?,
        })
    }
}

/// Signatures from a quorum of stake on one [`StateStatement`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StateCertificate {
    pub epoch: EpochNumber,
    pub claim: StateClaim,
    pub signers: SignerBitmap,
    pub proof: CertificateProof,
}

impl Encode for StateCertificate {
    fn encode(&self, out: &mut Vec<u8>) {
        self.epoch.encode(out);
        self.claim.encode(out);
        self.signers.encode(out);
        self.proof.encode(out);
    }
}

impl DecodeWith for StateCertificate {
    fn decode_with(reader: &mut Reader<'_>, wire: &Wire) -> Result<Self, DecodeError> {
        let epoch = EpochNumber::decode(reader)?;
        let claim = StateClaim::decode_with(reader, wire)?;
        let signers = SignerBitmap::decode(reader)?;
        let proof = CertificateProof::decode(reader, signers)?;
        Ok(Self {
            epoch,
            claim,
            signers,
            proof,
        })
    }
}

/// A state vote whose voter is a member and whose signature is valid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VerifiedStateVote {
    vote: StateVote,
    context: ProtocolContext,
    index: usize,
}

impl VerifiedStateVote {
    pub fn vote(&self) -> &StateVote {
        &self.vote
    }

    pub fn claim(&self) -> &StateClaim {
        &self.vote.claim
    }

    /// The voter's canonical index.
    pub fn index(&self) -> usize {
        self.index
    }
}

/// A state certificate whose signers hold quorum power and whose signatures
/// are valid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedStateCert {
    cert: StateCertificate,
    power: u128,
}

impl VerifiedStateCert {
    pub fn cert(&self) -> &StateCertificate {
        &self.cert
    }

    pub fn claim(&self) -> &StateClaim {
        &self.cert.claim
    }

    pub fn power(&self) -> u128 {
        self.power
    }
}

impl<V: Verifier> CertVerifier<V> {
    fn check_state_slot(&self, epoch: EpochNumber, claim: &StateClaim) -> Result<(), CertError> {
        if epoch != self.set().epoch() {
            return Err(CertError::WrongEpoch {
                expected: self.set().epoch(),
                found: epoch,
            });
        }
        if !is_certified_height(claim.height) {
            return Err(CertError::UncertifiedHeight(claim.height.get()));
        }
        if !commitments(self.context()).contains(&claim.commitment) {
            return Err(CertError::UnknownCommitment(claim.commitment));
        }
        Ok(())
    }

    fn state_statement(&self, epoch: EpochNumber, claim: StateClaim) -> StateStatement {
        StateStatement {
            context: *self.context(),
            epoch,
            claim,
        }
    }

    /// Checks a state vote: a certified height, a member, a valid signature.
    pub fn verify_state_vote(&self, vote: &StateVote) -> Result<VerifiedStateVote, CertError> {
        self.check_state_slot(vote.epoch, &vote.claim)?;
        let index = self.member(&vote.voter)?;
        let statement = self.state_statement(vote.epoch, vote.claim);
        self.check_signature(index, &statement, &vote.signature)?;
        Ok(VerifiedStateVote {
            vote: *vote,
            context: *self.context(),
            index,
        })
    }

    /// Checks a state certificate: a certified height, quorum power, and
    /// every signature.
    pub fn verify_state_cert(
        &self,
        cert: &StateCertificate,
    ) -> Result<VerifiedStateCert, CertError> {
        self.check_state_slot(cert.epoch, &cert.claim)?;
        let statement = self.state_statement(cert.epoch, cert.claim);
        let power = self.check_signers(cert.signers, &cert.proof, &statement)?;
        Ok(VerifiedStateCert {
            cert: cert.clone(),
            power,
        })
    }

    /// Forms a state certificate from verified votes for one claim, from
    /// distinct voters holding quorum power; signatures in index order.
    pub fn assemble_state_cert(
        &self,
        votes: &[VerifiedStateVote],
    ) -> Result<VerifiedStateCert, CertError> {
        let Some(first) = votes.first() else {
            return Err(CertError::BelowQuorum {
                power: 0,
                quorum: self.set().quorum(),
            });
        };
        let (epoch, claim) = (first.vote.epoch, first.vote.claim);
        self.check_state_slot(epoch, &claim)?;
        if votes
            .iter()
            .any(|v| v.context != *self.context() || v.vote.epoch != epoch || v.vote.claim != claim)
        {
            return Err(CertError::MixedStatements);
        }
        let signers = SignerBitmap::from_indices(votes.iter().map(|v| v.index), self.set().len())
            .map_err(CertError::Signers)?;
        let power = self.power_of(signers);
        if power < self.set().quorum() {
            return Err(CertError::BelowQuorum {
                power,
                quorum: self.set().quorum(),
            });
        }
        let mut ordered: Vec<&VerifiedStateVote> = votes.iter().collect();
        ordered.sort_by_key(|v| v.index);
        Ok(VerifiedStateCert {
            cert: StateCertificate {
                epoch,
                claim,
                signers,
                proof: CertificateProof::Individual(
                    ordered.iter().map(|v| v.vote.signature).collect(),
                ),
            },
            power,
        })
    }
}

/// Asks for the newest certified checkpoint above a height (D-130).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnapshotRequest {
    pub request_id: RequestId,
    /// Only a checkpoint strictly above this height is wanted.
    pub above: Height,
    /// From version 2: the epoch whose set the asker holds; the offer
    /// proves every later epoch's set from it (D-152, D-171). Absent before.
    pub epoch: Option<EpochNumber>,
}

impl Encode for SnapshotRequest {
    fn encode(&self, out: &mut Vec<u8>) {
        self.request_id.encode(out);
        self.above.encode(out);
        if let Some(epoch) = self.epoch {
            epoch.encode(out);
        }
    }
}

impl DecodeWith for SnapshotRequest {
    fn decode_with(reader: &mut Reader<'_>, wire: &Wire) -> Result<Self, DecodeError> {
        Ok(Self {
            request_id: RequestId::decode(reader)?,
            above: Height::decode(reader)?,
            epoch: if wire.is_v2() {
                Some(EpochNumber::decode(reader)?)
            } else {
                None
            },
        })
    }
}

/// D-152: the proof that epoch `e` ended and which set runs `e + 1`: the
/// state certificate at `e`'s boundary, signed by `e`'s set and naming the
/// next set's hash, and that set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EpochLink {
    pub certificate: StateCertificate,
    pub validators: Vec<crate::validator::ValidatorEntry>,
}

impl Encode for EpochLink {
    fn encode(&self, out: &mut Vec<u8>) {
        self.certificate.encode(out);
        self.validators.encode(out);
    }
}

impl DecodeWith for EpochLink {
    fn decode_with(reader: &mut Reader<'_>, wire: &Wire) -> Result<Self, DecodeError> {
        Ok(Self {
            certificate: StateCertificate::decode_with(reader, wire)?,
            validators: crate::epoch::decode_entries(reader)?,
        })
    }
}

/// A certified checkpoint: the certificate, the executor snapshot at its
/// height (`ExecutorSnapshot` bytes), and finalized blocks from below it to
/// a batch tip and that tip's child, with the child's QC (the D-66
/// committed-range format), which proves the range final.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotOffer {
    pub certificate: StateCertificate,
    pub snapshot: Vec<u8>,
    pub blocks: Vec<Block>,
    pub tip_qc: QuorumCertificate,
    /// From version 2: one link per epoch from the asker's to the
    /// checkpoint's, in order (D-171). Absent before.
    pub epochs: Option<Vec<EpochLink>>,
    /// From version 3: the commitment 2 certificate at the checkpoint's
    /// height, for the restored tree's root (D-203). Absent before.
    pub tree_certificate: Option<StateCertificate>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotResponse {
    pub request_id: RequestId,
    pub offer: Option<Box<SnapshotOffer>>,
}

impl Encode for SnapshotResponse {
    fn encode(&self, out: &mut Vec<u8>) {
        self.request_id.encode(out);
        match &self.offer {
            None => out.push(0),
            Some(offer) => {
                out.push(1);
                offer.certificate.encode(out);
                crate::codec::encode_bytes(&offer.snapshot, out);
                offer.blocks.encode(out);
                offer.tip_qc.encode(out);
                if let Some(epochs) = &offer.epochs {
                    epochs.encode(out);
                }
                if let Some(tree) = &offer.tree_certificate {
                    tree.encode(out);
                }
            }
        }
    }
}

impl DecodeWith for SnapshotResponse {
    fn decode_with(reader: &mut Reader<'_>, wire: &Wire) -> Result<Self, DecodeError> {
        let limits = wire.limits();
        let request_id = RequestId::decode(reader)?;
        let offer = match u8::decode(reader)? {
            0 => None,
            1 => {
                let certificate = StateCertificate::decode_with(reader, wire)?;
                let len = u32::decode(reader)?;
                if u64::from(len) > MAX_SNAPSHOT_BYTES {
                    return Err(DecodeError::LengthLimit {
                        len,
                        max: u32::try_from(MAX_SNAPSHOT_BYTES).unwrap_or(u32::MAX),
                    });
                }
                let snapshot = reader
                    .take(usize::try_from(len).map_err(|_| DecodeError::Invalid("length"))?)?
                    .to_vec();
                let count = bounded_len(reader, limits.max_sync_blocks)?;
                let mut blocks = Vec::with_capacity(count);
                for _ in 0..count {
                    blocks.push(Block::decode_with(reader, wire)?);
                }
                let tip_qc = QuorumCertificate::decode(reader)?;
                let epochs = if wire.is_v2() {
                    let count =
                        bounded_len(reader, u32::try_from(MAX_EPOCH_LINKS).unwrap_or(u32::MAX))?;
                    let mut epochs = Vec::with_capacity(count);
                    for _ in 0..count {
                        epochs.push(EpochLink::decode_with(reader, wire)?);
                    }
                    Some(epochs)
                } else {
                    None
                };
                let tree_certificate = if wire.is_v3() {
                    Some(StateCertificate::decode_with(reader, wire)?)
                } else {
                    None
                };
                Some(Box::new(SnapshotOffer {
                    certificate,
                    snapshot,
                    blocks,
                    tip_qc,
                    epochs,
                    tree_certificate,
                }))
            }
            tag => {
                return Err(DecodeError::InvalidTag {
                    type_name: "SnapshotResponse",
                    tag,
                });
            }
        };
        Ok(Self { request_id, offer })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::params::decode_exact_with;
    use crate::primitives::Round;
    use crate::statement::VoteStatement;
    use crate::test_scheme::{FakeScheme, context, fake_set};
    use crate::validator::ValidatorSet;

    fn claim(height: u64, root: u8) -> StateClaim {
        StateClaim {
            height: Height::new(height),
            block_id: BlockId::new(Digest::new([7; 32])),
            commitment: COMMITMENT_LTHASH,
            state_root: Digest::new([root; 32]),
            next_set_hash: None,
        }
    }

    fn certs(set: &ValidatorSet) -> CertVerifier<FakeScheme> {
        CertVerifier::new(
            context(1),
            set,
            BlockId::new(Digest::new([0; 32])),
            &FakeScheme,
        )
    }

    #[test]
    fn votes_assemble_into_a_certificate_that_verifies() {
        let (set, signers) = fake_set(&[1, 1, 1, 1]);
        let v = certs(&set);
        let votes: Vec<VerifiedStateVote> = (0..3)
            .map(|i| {
                let vote = StateVote::sign(
                    &signers[i],
                    context(1),
                    EpochNumber::ZERO,
                    claim(20, 1),
                    set.validators()[i].id(),
                );
                let bytes = vote.to_canonical_bytes();
                assert_eq!(bytes.len(), 8 + 73 + 32 + 64);
                assert_eq!(
                    decode_exact_with::<StateVote>(&bytes, &Wire::DEFAULT),
                    Ok(vote)
                );
                v.verify_state_vote(&vote).unwrap()
            })
            .collect();
        let cert = v.assemble_state_cert(&votes).unwrap();
        assert_eq!(v.verify_state_cert(cert.cert()).unwrap(), cert);
        let bytes = cert.cert().to_canonical_bytes();
        let back: StateCertificate = decode_exact_with(&bytes, &Wire::DEFAULT).unwrap();
        assert_eq!(&back, cert.cert());
        assert!(matches!(
            v.assemble_state_cert(&votes[..2]),
            Err(CertError::BelowQuorum { .. })
        ));
        // A different root does not join the same certificate.
        let other = v
            .verify_state_vote(&StateVote::sign(
                &signers[3],
                context(1),
                EpochNumber::ZERO,
                claim(20, 2),
                set.validators()[3].id(),
            ))
            .unwrap();
        assert_eq!(
            v.assemble_state_cert(&[votes[0], votes[1], other]),
            Err(CertError::MixedStatements)
        );
        // A tampered root fails the signatures.
        let mut forged = cert.cert().clone();
        forged.claim.state_root = Digest::new([9; 32]);
        assert!(matches!(
            v.verify_state_cert(&forged),
            Err(CertError::BadSignature { .. })
        ));
        // Another epoch's label is refused, for a vote and a certificate,
        // before any signature is checked.
        let wrong_epoch = CertError::WrongEpoch {
            expected: EpochNumber::ZERO,
            found: EpochNumber::new(1),
        };
        let epoch_one = StateVote::sign(
            &signers[0],
            context(1),
            EpochNumber::new(1),
            claim(20, 1),
            set.validators()[0].id(),
        );
        assert_eq!(v.verify_state_vote(&epoch_one), Err(wrong_epoch.clone()));
        let mut relabelled = cert.cert().clone();
        relabelled.epoch = EpochNumber::new(1);
        assert_eq!(v.verify_state_cert(&relabelled), Err(wrong_epoch));
    }

    #[test]
    fn only_certified_heights_and_the_state_domain_count() {
        let (set, signers) = fake_set(&[1, 1, 1, 1]);
        let v = certs(&set);
        for height in [0, 7, 15] {
            let vote = StateVote::sign(
                &signers[0],
                context(1),
                EpochNumber::ZERO,
                claim(height, 1),
                set.validators()[0].id(),
            );
            assert_eq!(
                v.verify_state_vote(&vote),
                Err(CertError::UncertifiedHeight(height))
            );
        }
        // A consensus vote over the same bytes is not a state vote.
        let mut vote = StateVote::sign(
            &signers[0],
            context(1),
            EpochNumber::ZERO,
            claim(10, 1),
            set.validators()[0].id(),
        );
        let statement = StateStatement {
            context: context(1),
            epoch: EpochNumber::ZERO,
            claim: vote.claim,
        };
        let consensus = VoteStatement {
            context: context(1),
            epoch: EpochNumber::ZERO,
            view: Round::new(1),
            block_id: vote.claim.block_id,
        };
        assert_ne!(
            statement.to_canonical_bytes(),
            consensus.to_canonical_bytes()
        );
        vote.signature = consensus.sign_with(&signers[0]);
        assert!(matches!(
            v.verify_state_vote(&vote),
            Err(CertError::BadSignature { .. })
        ));
    }

    #[test]
    fn snapshot_messages_round_trip() {
        let limits = Wire::DEFAULT;
        let request = SnapshotRequest {
            request_id: RequestId::new(3),
            above: Height::new(1_000),
            epoch: None,
        };
        let bytes = request.to_canonical_bytes();
        assert_eq!(
            decode_exact_with::<SnapshotRequest>(&bytes, &limits),
            Ok(request)
        );
        // D-171: version 2 adds the asker's epoch, and only version 2.
        let v2 = Wire::with_epochs(2, crate::ProtocolLimits::DEFAULT, 1_000);
        let asked = SnapshotRequest {
            epoch: Some(EpochNumber::new(3)),
            ..request
        };
        let long = asked.to_canonical_bytes();
        assert_eq!(long.len(), bytes.len() + 8);
        assert_eq!(decode_exact_with::<SnapshotRequest>(&long, &v2), Ok(asked));
        assert!(decode_exact_with::<SnapshotRequest>(&bytes, &v2).is_err());
        assert!(decode_exact_with::<SnapshotRequest>(&long, &limits).is_err());
        let none = SnapshotResponse {
            request_id: RequestId::new(3),
            offer: None,
        };
        let bytes = none.to_canonical_bytes();
        assert_eq!(
            decode_exact_with::<SnapshotResponse>(&bytes, &limits),
            Ok(none)
        );
    }
}
