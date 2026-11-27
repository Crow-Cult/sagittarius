//! Evidence that one validator signed two conflicting statements for one
//! slot (M9, D-218, D-220): the body of a payload entry of kind
//! [`ENTRY_EVIDENCE`], from protocol version 5.
//!
//! ```text
//! Evidence = offender_key [32] ‖ epoch u64 ‖ validators Vec<ValidatorEntry> ‖ offence
//! offence  = 0x00 Proposals   ‖ round u64  ‖ block_a ‖ sig_a ‖ block_b ‖ sig_b
//!          | 0x01 Votes       ‖ view u64   ‖ block_a ‖ sig_a ‖ block_b ‖ sig_b
//!          | 0x02 StateClaims ‖ height u64 ‖ commitment u8 ‖ claim_a ‖ sig_a ‖ claim_b ‖ sig_b
//! claim    = block_id [32] ‖ state_root [32] [‖ next_set_hash [32], boundary heights only]
//! ```
//!
//! The verification review's required case (2026-11-10): evidence keeps both
//! signed statements; both verify against the epoch's set; identical
//! statements are refused (the encoding needs `a < b`), and different slots
//! cannot be encoded at all (both statements share one round, view, or
//! height and commitment).

use std::cmp::Ordering;

use crate::codec::{Decode, DecodeError, Encode, Reader};
use crate::context::ProtocolContext;
use crate::domain::Domain;
use crate::epoch::{decode_entries, entries_hash};
use crate::params::{DecodeWith, Wire};
use crate::primitives::{
    BlockId, Digest, EpochNumber, Height, PublicKeyBytes, Round, SignatureBytes, TxId, ValidatorId,
};
use crate::scheme::{Hasher, SignatureCheck, Verifier};
use crate::state_cert::{StateClaim, StateStatement};
use crate::statement::{ProposalStatement, VoteStatement};
use crate::validator::{ValidatorEntry, ValidatorIdScheme, ValidatorSet};

/// Evidence of an offence, from protocol version 5 (D-218).
pub const ENTRY_EVIDENCE: u8 = 0x04;
/// A validator key naming its operator account, once (D-217), from
/// protocol version 5.
pub const ENTRY_REGISTRATION: u8 = 0x05;

/// What a state claim says beyond its slot (height and commitment).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClaimBody {
    pub block_id: BlockId,
    pub state_root: Digest,
    /// At boundary heights only (D-152).
    pub next_set_hash: Option<Digest>,
}

impl ClaimBody {
    fn bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(96);
        self.block_id.encode(&mut out);
        self.state_root.encode(&mut out);
        if let Some(next) = self.next_set_hash {
            next.encode(&mut out);
        }
        out
    }

    fn claim(&self, height: Height, commitment: u8) -> StateClaim {
        StateClaim {
            height,
            block_id: self.block_id,
            commitment,
            state_root: self.state_root,
            next_set_hash: self.next_set_hash,
        }
    }
}

/// The two conflicting statements, in canonical order (`a < b`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offence {
    Proposals {
        round: Round,
        blocks: [BlockId; 2],
        signatures: [SignatureBytes; 2],
    },
    Votes {
        view: Round,
        blocks: [BlockId; 2],
        signatures: [SignatureBytes; 2],
    },
    StateClaims {
        height: Height,
        commitment: u8,
        claims: [ClaimBody; 2],
        signatures: [SignatureBytes; 2],
    },
}

/// The slot an offence names: two statements for it that differ are an
/// offence (D-218).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Slot {
    Proposal(Round),
    Vote(Round),
    State(Height, u8),
}

impl Offence {
    pub fn slot(&self) -> Slot {
        match *self {
            Self::Proposals { round, .. } => Slot::Proposal(round),
            Self::Votes { view, .. } => Slot::Vote(view),
            Self::StateClaims {
                height, commitment, ..
            } => Slot::State(height, commitment),
        }
    }
}

/// Why evidence does not decode or is not well formed (`Malformed`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EvidenceError {
    /// The two statements are identical, or not in canonical order.
    Order,
    /// A commitment other than 1 or 2.
    Commitment,
    /// A state claim's height outside its epoch.
    Height,
    /// The set is not valid as genesis requires.
    Set,
    /// The offender's key may not be a validator's (D-142).
    Key,
}

impl Evidence {
    /// Two signed statements of one kind for one slot, in either order:
    /// `None` when they are the same statement.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        offender: PublicKeyBytes,
        epoch: EpochNumber,
        validators: Vec<ValidatorEntry>,
        slot: Slot,
        first: (ClaimOrBlock, SignatureBytes),
        second: (ClaimOrBlock, SignatureBytes),
    ) -> Option<Self> {
        let (a, b) = match first.0.cmp(&second.0) {
            Ordering::Less => (first, second),
            Ordering::Greater => (second, first),
            Ordering::Equal => return None,
        };
        let signatures = [a.1, b.1];
        let offence = match (slot, a.0, b.0) {
            (Slot::Proposal(round), ClaimOrBlock::Block(x), ClaimOrBlock::Block(y)) => {
                Offence::Proposals {
                    round,
                    blocks: [x, y],
                    signatures,
                }
            }
            (Slot::Vote(view), ClaimOrBlock::Block(x), ClaimOrBlock::Block(y)) => Offence::Votes {
                view,
                blocks: [x, y],
                signatures,
            },
            (Slot::State(height, commitment), ClaimOrBlock::Claim(x), ClaimOrBlock::Claim(y)) => {
                Offence::StateClaims {
                    height,
                    commitment,
                    claims: [x, y],
                    signatures,
                }
            }
            _ => return None,
        };
        Some(Self {
            offender,
            epoch,
            validators,
            offence,
        })
    }
}

/// What a statement names beyond its slot, ordered as the encoding orders
/// it (D-220).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClaimOrBlock {
    Block(BlockId),
    Claim(ClaimBody),
}

impl ClaimOrBlock {
    fn bytes(&self) -> Vec<u8> {
        match self {
            Self::Block(b) => b.as_bytes().to_vec(),
            Self::Claim(c) => c.bytes(),
        }
    }
}

impl PartialOrd for ClaimOrBlock {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for ClaimOrBlock {
    fn cmp(&self, other: &Self) -> Ordering {
        self.bytes().cmp(&other.bytes())
    }
}

/// Evidence against `offender`, a member of `epoch`'s set `validators`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Evidence {
    pub offender: PublicKeyBytes,
    pub epoch: EpochNumber,
    pub validators: Vec<ValidatorEntry>,
    pub offence: Offence,
}

impl Evidence {
    /// The offender's validator ID.
    pub fn offender_id(&self, ids: &impl ValidatorIdScheme) -> ValidatorId {
        ids.validator_id(&self.offender)
    }

    /// `BLAKE3(Evidence domain, context ‖ Evidence)`: its ID in `/tx/{id}`.
    pub fn id(&self, hasher: &impl Hasher, context: &ProtocolContext) -> TxId {
        let mut bytes = context.to_canonical_bytes();
        self.encode(&mut bytes);
        TxId::new(hasher.digest(Domain::Evidence, &bytes))
    }

    /// The set's hash as the epoch record keeps it (D-220).
    pub fn set_hash(&self, hasher: &impl Hasher) -> Digest {
        entries_hash(hasher, self.epoch, &self.validators)
    }

    /// The set, valid as genesis requires, and the offender's key usable
    /// (D-142): what decoding cannot check alone.
    pub fn check(
        &self,
        ids: &impl ValidatorIdScheme,
        verifier: &impl Verifier,
    ) -> Result<ValidatorSet, EvidenceError> {
        verifier
            .check_key(&self.offender)
            .map_err(|_| EvidenceError::Key)?;
        if self
            .validators
            .iter()
            .any(|v| verifier.check_key(&v.public_key).is_err())
        {
            return Err(EvidenceError::Set);
        }
        ValidatorSet::try_new(self.epoch, self.validators.clone(), ids)
            .map_err(|_| EvidenceError::Set)
    }

    /// The offender's entry in the set, if it is a member.
    pub fn member(&self) -> Option<&ValidatorEntry> {
        self.validators
            .iter()
            .find(|v| v.public_key == self.offender)
    }

    /// The two signed statements, rebuilt under `context`: (domain, bytes,
    /// signature) each.
    pub fn statements(&self, context: ProtocolContext) -> [(Domain, Vec<u8>, SignatureBytes); 2] {
        let epoch = self.epoch;
        match self.offence {
            Offence::Proposals {
                round,
                blocks,
                signatures,
            } => [0, 1].map(|i| {
                let s = ProposalStatement {
                    context,
                    epoch,
                    round,
                    block_id: blocks[i],
                };
                (
                    Domain::ProposalSignature,
                    s.to_canonical_bytes(),
                    signatures[i],
                )
            }),
            Offence::Votes {
                view,
                blocks,
                signatures,
            } => [0, 1].map(|i| {
                let s = VoteStatement {
                    context,
                    epoch,
                    view,
                    block_id: blocks[i],
                };
                (Domain::VoteSignature, s.to_canonical_bytes(), signatures[i])
            }),
            Offence::StateClaims {
                height,
                commitment,
                claims,
                signatures,
            } => [0, 1].map(|i| {
                let s = StateStatement {
                    context,
                    epoch,
                    claim: claims[i].claim(height, commitment),
                };
                (
                    Domain::StateSignature,
                    s.to_canonical_bytes(),
                    signatures[i],
                )
            }),
        }
    }

    /// Whether both statements verify under the offender's key, checked as
    /// one batch (D-137).
    pub fn verify(&self, context: ProtocolContext, verifier: &impl Verifier) -> bool {
        let statements = self.statements(context);
        let checks: Vec<SignatureCheck<'_>> = statements
            .iter()
            .map(|(domain, bytes, signature)| SignatureCheck {
                key: &self.offender,
                domain: *domain,
                statement: bytes,
                signature,
            })
            .collect();
        verifier.verify_batch(&checks).iter().all(Result::is_ok)
    }

    /// `ENTRY_EVIDENCE ‖ Evidence`.
    pub fn entry(&self) -> Vec<u8> {
        let mut out = vec![ENTRY_EVIDENCE];
        self.encode(&mut out);
        out
    }
}

impl Encode for Evidence {
    fn encode(&self, out: &mut Vec<u8>) {
        self.offender.encode(out);
        self.epoch.encode(out);
        self.validators.encode(out);
        match self.offence {
            Offence::Proposals {
                round,
                blocks,
                signatures,
            }
            | Offence::Votes {
                view: round,
                blocks,
                signatures,
            } => {
                out.push(u8::from(matches!(self.offence, Offence::Votes { .. })));
                round.encode(out);
                for i in 0..2 {
                    blocks[i].encode(out);
                    signatures[i].encode(out);
                }
            }
            Offence::StateClaims {
                height,
                commitment,
                claims,
                signatures,
            } => {
                out.push(2);
                height.encode(out);
                commitment.encode(out);
                for i in 0..2 {
                    out.extend_from_slice(&claims[i].bytes());
                    signatures[i].encode(out);
                }
            }
        }
    }
}

fn decode_claim(reader: &mut Reader<'_>, boundary: bool) -> Result<ClaimBody, DecodeError> {
    Ok(ClaimBody {
        block_id: BlockId::decode(reader)?,
        state_root: Digest::decode(reader)?,
        next_set_hash: if boundary {
            Some(Digest::decode(reader)?)
        } else {
            None
        },
    })
}

impl DecodeWith for Evidence {
    /// The encoding's own rules: canonical order, a commitment of 1 or 2, a
    /// state claim's height inside its epoch. The set's validity and the
    /// offender's key need [`Evidence::check`].
    fn decode_with(reader: &mut Reader<'_>, wire: &Wire) -> Result<Self, DecodeError> {
        let invalid = |what| DecodeError::Invalid(what);
        let offender = PublicKeyBytes::decode(reader)?;
        let epoch = EpochNumber::decode(reader)?;
        let validators = decode_entries(reader)?;
        let tag = u8::decode(reader)?;
        let offence = match tag {
            0 | 1 => {
                let round = Round::decode(reader)?;
                let a = BlockId::decode(reader)?;
                let sa = SignatureBytes::decode(reader)?;
                let b = BlockId::decode(reader)?;
                let sb = SignatureBytes::decode(reader)?;
                if a >= b {
                    return Err(invalid("evidence statements not in canonical order"));
                }
                if tag == 0 {
                    Offence::Proposals {
                        round,
                        blocks: [a, b],
                        signatures: [sa, sb],
                    }
                } else {
                    Offence::Votes {
                        view: round,
                        blocks: [a, b],
                        signatures: [sa, sb],
                    }
                }
            }
            2 => {
                let height = Height::decode(reader)?;
                let commitment = u8::decode(reader)?;
                if !(1..=2).contains(&commitment) {
                    return Err(invalid("evidence commitment"));
                }
                let length = wire.epoch_length.unwrap_or(0);
                if length == 0 || height.get() == 0 || (height.get() - 1) / length != epoch.get() {
                    return Err(invalid("evidence state claim outside its epoch"));
                }
                let boundary = wire.is_boundary(height);
                let a = decode_claim(reader, boundary)?;
                let sa = SignatureBytes::decode(reader)?;
                let b = decode_claim(reader, boundary)?;
                let sb = SignatureBytes::decode(reader)?;
                if a.bytes() >= b.bytes() {
                    return Err(invalid("evidence statements not in canonical order"));
                }
                Offence::StateClaims {
                    height,
                    commitment,
                    claims: [a, b],
                    signatures: [sa, sb],
                }
            }
            _ => return Err(invalid("evidence offence tag")),
        };
        Ok(Self {
            offender,
            epoch,
            validators,
            offence,
        })
    }
}

/// A validator key naming its operator account, once (D-217, D-220): the
/// body of a payload entry of kind [`ENTRY_REGISTRATION`].
///
/// ```text
/// Registration     = validator_key [32] ‖ operator [32] ‖ signature [64]
/// RegistrationStmt = context ‖ validator_key ‖ operator
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Registration {
    pub key: PublicKeyBytes,
    pub operator: crate::primitives::AccountId,
    pub signature: SignatureBytes,
}

impl Registration {
    /// `key` registers `operator` under `context`, signed by `signer`
    /// (operators' tools and tests).
    pub fn sign(
        signer: &impl crate::scheme::Signer,
        context: ProtocolContext,
        operator: crate::primitives::AccountId,
    ) -> Self {
        let key = signer.public_key();
        let statement = Self::statement_for(context, &key, &operator);
        Self {
            key,
            operator,
            signature: signer.sign(Domain::OperatorRegistration, &statement),
        }
    }

    fn statement_for(
        context: ProtocolContext,
        key: &PublicKeyBytes,
        operator: &crate::primitives::AccountId,
    ) -> Vec<u8> {
        let mut out = context.to_canonical_bytes();
        key.encode(&mut out);
        operator.encode(&mut out);
        out
    }

    /// `context ‖ validator_key ‖ operator`: what the key signs.
    pub fn statement(&self, context: ProtocolContext) -> Vec<u8> {
        Self::statement_for(context, &self.key, &self.operator)
    }

    /// `BLAKE3(Registration domain, statement)`: its ID in `/tx/{id}`.
    pub fn id(&self, hasher: &impl Hasher, context: ProtocolContext) -> TxId {
        TxId::new(hasher.digest(Domain::Registration, &self.statement(context)))
    }

    /// The validator it registers.
    pub fn validator(&self, ids: &impl ValidatorIdScheme) -> ValidatorId {
        ids.validator_id(&self.key)
    }

    /// Whether the key signed it under `context`.
    pub fn verify(&self, context: ProtocolContext, verifier: &impl Verifier) -> bool {
        verifier
            .verify(
                &self.key,
                Domain::OperatorRegistration,
                &self.statement(context),
                &self.signature,
            )
            .is_ok()
    }

    /// `ENTRY_REGISTRATION ‖ Registration`.
    pub fn entry(&self) -> Vec<u8> {
        let mut out = vec![ENTRY_REGISTRATION];
        self.encode(&mut out);
        out
    }
}

impl Encode for Registration {
    fn encode(&self, out: &mut Vec<u8>) {
        self.key.encode(out);
        self.operator.encode(out);
        self.signature.encode(out);
    }
}

impl Decode for Registration {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            key: PublicKeyBytes::decode(reader)?,
            operator: crate::primitives::AccountId::decode(reader)?,
            signature: SignatureBytes::decode(reader)?,
        })
    }
}
