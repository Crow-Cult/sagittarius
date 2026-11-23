//! Epoch wire types (M6): set changes, their signed statement, and epoch
//! records. E6.2 fixes their encodings; E6.3 executes set changes and E6.5
//! runs the handoff (`docs/protocol.md`, "Epochs and reconfiguration").

use crate::bitmap::SignerBitmap;
use crate::codec::{Decode, DecodeError, Encode, Reader};
use crate::context::ProtocolContext;
use crate::domain::Domain;
use crate::primitives::{BlockId, Digest, EpochNumber, Height, SignatureBytes};
use crate::scheme::Hasher;
use crate::statement::Statement;
use crate::validator::{
    MAX_VALIDATORS, ValidatorEntry, ValidatorIdScheme, ValidatorSet, ValidatorSetError,
};

/// The validator entries of a set, at most [`MAX_VALIDATORS`], as genesis
/// encodes them: `count u32 ‖ (id ‖ key ‖ power)*`.
pub(crate) fn decode_entries(reader: &mut Reader<'_>) -> Result<Vec<ValidatorEntry>, DecodeError> {
    let count = u32::decode(reader)?;
    let max = u32::try_from(MAX_VALIDATORS).unwrap_or(u32::MAX);
    if count > max {
        return Err(DecodeError::LengthLimit { len: count, max });
    }
    (0..count).map(|_| ValidatorEntry::decode(reader)).collect()
}

/// `BLAKE3(ValidatorSet domain, epoch ‖ entries)`: the hash the leader
/// schedule uses (D-13), for the set of `entries` running `epoch`.
pub fn entries_hash(
    hasher: &impl Hasher,
    epoch: EpochNumber,
    entries: &[ValidatorEntry],
) -> Digest {
    let mut bytes = Vec::new();
    epoch.encode(&mut bytes);
    entries.to_vec().encode(&mut bytes);
    hasher.digest(Domain::ValidatorSet, &bytes)
}

/// A validator-set change (D-149), the body of a payload entry of kind
/// `ENTRY_SET_CHANGE`: `next_epoch ‖ validators ‖ signers ‖ signatures`.
/// The signatures are by the signers (in bitmap order) of the current epoch's
/// set over [`SetChangeStatement`]; their count equals the bitmap's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetChange {
    pub next_epoch: EpochNumber,
    /// The full next set, in ascending ID order.
    pub validators: Vec<ValidatorEntry>,
    pub signers: SignerBitmap,
    pub signatures: Vec<SignatureBytes>,
}

impl SetChange {
    /// The next set; fails as genesis does on an invalid one (`InvalidSet`).
    pub fn set(
        &self,
        id_scheme: &impl ValidatorIdScheme,
    ) -> Result<ValidatorSet, ValidatorSetError> {
        ValidatorSet::try_new(self.next_epoch, self.validators.clone(), id_scheme)
    }

    /// What the current epoch's validators sign for this change.
    pub fn statement(
        &self,
        context: ProtocolContext,
        epoch: EpochNumber,
        hasher: &impl Hasher,
    ) -> SetChangeStatement {
        SetChangeStatement {
            context,
            epoch,
            next_epoch: self.next_epoch,
            set_hash: entries_hash(hasher, self.next_epoch, &self.validators),
        }
    }
}

impl Encode for SetChange {
    fn encode(&self, out: &mut Vec<u8>) {
        self.next_epoch.encode(out);
        self.validators.encode(out);
        self.signers.encode(out);
        self.signatures.encode(out);
    }
}

impl Decode for SetChange {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let next_epoch = EpochNumber::decode(reader)?;
        let validators = decode_entries(reader)?;
        let signers = SignerBitmap::decode(reader)?;
        let count = u32::decode(reader)?;
        if count != signers.count() {
            return Err(DecodeError::Invalid("signature count differs from signers"));
        }
        let signatures = (0..count)
            .map(|_| SignatureBytes::decode(reader))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            next_epoch,
            validators,
            signers,
            signatures,
        })
    }
}

/// `context ‖ epoch ‖ next_epoch ‖ set_hash`, signed in the
/// `SetChangeSignature` domain (D-149).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetChangeStatement {
    pub context: ProtocolContext,
    pub epoch: EpochNumber,
    pub next_epoch: EpochNumber,
    pub set_hash: Digest,
}

impl Encode for SetChangeStatement {
    fn encode(&self, out: &mut Vec<u8>) {
        self.context.encode(out);
        self.epoch.encode(out);
        self.next_epoch.encode(out);
        self.set_hash.encode(out);
    }
}

impl Statement for SetChangeStatement {
    const DOMAIN: Domain = Domain::SetChangeSignature;
}

/// One epoch's record (E6.1): `epoch ‖ first_height ‖ validators ‖ closing`.
/// The set hash is derived from the set, never stored (D-160); `closing` is
/// the epoch's closing block once it has ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EpochRecord {
    pub epoch: EpochNumber,
    /// `epoch · epoch_length + 1`; 1 for epoch 0 (D-150).
    pub first_height: Height,
    pub validators: Vec<ValidatorEntry>,
    pub closing: Option<BlockId>,
}

impl EpochRecord {
    /// The record of `epoch` with `validators`, not yet ended.
    pub fn open(epoch: EpochNumber, epoch_length: u64, validators: Vec<ValidatorEntry>) -> Self {
        Self {
            epoch,
            first_height: Height::new(epoch.get().saturating_mul(epoch_length).saturating_add(1)),
            validators,
            closing: None,
        }
    }

    pub fn set_hash(&self, hasher: &impl Hasher) -> Digest {
        entries_hash(hasher, self.epoch, &self.validators)
    }
}

impl Encode for EpochRecord {
    fn encode(&self, out: &mut Vec<u8>) {
        self.epoch.encode(out);
        self.first_height.encode(out);
        self.validators.encode(out);
        self.closing.encode(out);
    }
}

impl Decode for EpochRecord {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            epoch: EpochNumber::decode(reader)?,
            first_height: Height::decode(reader)?,
            validators: decode_entries(reader)?,
            closing: Option::<BlockId>::decode(reader)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::{DecodeLimits, decode_exact};
    use crate::test_scheme::{FakeHasher, context, fake_set};

    fn entries() -> Vec<ValidatorEntry> {
        let (set, _) = fake_set(&[1, 2, 3, 4]);
        set.validators()
            .iter()
            .map(|v| ValidatorEntry {
                id: v.id(),
                public_key: *v.public_key(),
                voting_power: v.voting_power(),
            })
            .collect()
    }

    fn limits() -> DecodeLimits {
        DecodeLimits::new(1 << 16, 1 << 16)
    }

    #[test]
    fn the_set_hash_is_the_schedule_hash_of_the_next_set() {
        let change = SetChange {
            next_epoch: EpochNumber::new(1),
            validators: entries(),
            signers: SignerBitmap::from_indices([0, 1, 2], 4).unwrap(),
            signatures: vec![SignatureBytes::new([7; 64]); 3],
        };
        let set = change.set(&FakeHasher).unwrap();
        let statement = change.statement(context(1), EpochNumber::ZERO, &FakeHasher);
        assert_eq!(
            statement.set_hash,
            FakeHasher.digest(Domain::ValidatorSet, &set.to_canonical_bytes())
        );
        assert_eq!(statement.to_canonical_bytes().len(), 34 + 8 + 8 + 32);
    }

    #[test]
    fn a_set_change_has_one_encoding() {
        let change = SetChange {
            next_epoch: EpochNumber::new(1),
            validators: entries(),
            signers: SignerBitmap::from_indices([0, 2, 3], 4).unwrap(),
            signatures: vec![SignatureBytes::new([7; 64]); 3],
        };
        let bytes = change.to_canonical_bytes();
        assert_eq!(bytes.len(), 8 + 4 + 4 * 72 + 16 + 4 + 3 * 64);
        assert_eq!(decode_exact(&bytes, limits()), Ok(change.clone()));
        // A signature count that differs from the signers is refused.
        let mut short = change;
        short.signatures.pop();
        assert_eq!(
            decode_exact::<SetChange>(&short.to_canonical_bytes(), limits()),
            Err(DecodeError::Invalid("signature count differs from signers"))
        );
        // More than the validator limit is refused before reading entries.
        let mut many = 8u64.to_be_bytes().to_vec();
        many.extend_from_slice(&129u32.to_be_bytes());
        assert_eq!(
            decode_exact::<SetChange>(&many, limits()),
            Err(DecodeError::LengthLimit { len: 129, max: 128 })
        );
    }

    #[test]
    fn an_epoch_record_round_trips_open_and_closed() {
        let open = EpochRecord::open(EpochNumber::new(2), 1_000, entries());
        assert_eq!(open.first_height, Height::new(2_001));
        let bytes = open.to_canonical_bytes();
        assert_eq!(bytes.len(), 8 + 8 + 4 + 4 * 72 + 1);
        assert_eq!(decode_exact(&bytes, limits()), Ok(open.clone()));
        let closed = EpochRecord {
            closing: Some(BlockId::new(Digest::new([9; 32]))),
            ..open.clone()
        };
        assert_eq!(
            decode_exact(&closed.to_canonical_bytes(), limits()),
            Ok(closed)
        );
        assert_ne!(
            open.set_hash(&FakeHasher),
            EpochRecord::open(EpochNumber::new(3), 1_000, entries()).set_hash(&FakeHasher)
        );
    }
}
