//! Validator identities and the immutable per-epoch validator set.

use std::fmt;
use std::num::NonZeroU128;
use std::sync::Arc;

use crate::codec::{Decode, DecodeError, Encode, Reader};
use crate::primitives::{EpochNumber, PublicKeyBytes, ValidatorId, VotingPower};
use crate::quorum::{quorum_threshold, weak_quorum_threshold};

/// Derives a validator's identity from its consensus public key.
///
/// Implemented by `sagittarius-crypto`; every node in a network must use the
/// same scheme, fixed by the protocol version.
pub trait ValidatorIdScheme {
    fn validator_id(&self, key: &PublicKeyBytes) -> ValidatorId;
}

/// Untrusted validator record, as read from genesis or the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ValidatorEntry {
    pub id: ValidatorId,
    pub public_key: PublicKeyBytes,
    pub voting_power: VotingPower,
}

impl Encode for ValidatorEntry {
    fn encode(&self, out: &mut Vec<u8>) {
        self.id.encode(out);
        self.public_key.encode(out);
        self.voting_power.encode(out);
    }
}

impl Decode for ValidatorEntry {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            id: ValidatorId::decode(reader)?,
            public_key: PublicKeyBytes::decode(reader)?,
            voting_power: VotingPower::decode(reader)?,
        })
    }
}

/// Validator whose identity has been checked against its key.
///
/// Network addresses are local routing hints and deliberately not part of
/// consensus identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Validator {
    id: ValidatorId,
    public_key: PublicKeyBytes,
    voting_power: VotingPower,
}

impl Validator {
    pub fn id(&self) -> ValidatorId {
        self.id
    }

    pub fn public_key(&self) -> &PublicKeyBytes {
        &self.public_key
    }

    pub fn voting_power(&self) -> VotingPower {
        self.voting_power
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValidatorSetError {
    Empty,
    TooMany { count: usize, max: usize },
    IdMismatch { index: usize },
    ZeroPower { index: usize },
    DuplicateId { index: usize },
    NotCanonicalOrder { index: usize },
}

impl fmt::Display for ValidatorSetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "validator set is empty"),
            Self::TooMany { count, max } => write!(f, "{count} validators exceeds limit {max}"),
            Self::IdMismatch { index } => {
                write!(f, "validator {index}: id does not match public key")
            }
            Self::ZeroPower { index } => write!(f, "validator {index}: zero voting power"),
            Self::DuplicateId { index } => write!(f, "validator {index}: duplicate id"),
            Self::NotCanonicalOrder { index } => {
                write!(f, "validator {index}: ids are not in ascending order")
            }
        }
    }
}

impl std::error::Error for ValidatorSetError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PowerError {
    UnknownValidator(ValidatorId),
    DuplicateValidator(ValidatorId),
}

impl fmt::Display for PowerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownValidator(id) => write!(f, "unknown validator {id}"),
            Self::DuplicateValidator(id) => write!(f, "validator {id} counted twice"),
        }
    }
}

impl std::error::Error for PowerError {}

/// Active validators of one epoch, sorted by ascending ID.
///
/// A validator's index in this order is its position in certificate signer
/// bitmaps.
/// Cheap to clone: the validators are shared, so every epoch's verifiers can
/// own their set (D-165).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidatorSet {
    epoch: EpochNumber,
    validators: Arc<[Validator]>,
    /// `cumulative_power[i]` is the summed power of validators `0..=i`.
    cumulative_power: Arc<[u128]>,
    total_power: NonZeroU128,
}

/// Protocol version 0 limit on active validators per epoch.
pub const MAX_VALIDATORS: usize = 128;

impl ValidatorSet {
    /// Entries must already be in strictly ascending ID order. Because IDs are
    /// derived from keys, a repeated key is rejected as a duplicate ID.
    pub fn try_new(
        epoch: EpochNumber,
        entries: Vec<ValidatorEntry>,
        id_scheme: &impl ValidatorIdScheme,
    ) -> Result<Self, ValidatorSetError> {
        if entries.is_empty() {
            return Err(ValidatorSetError::Empty);
        }
        if entries.len() > MAX_VALIDATORS {
            return Err(ValidatorSetError::TooMany {
                count: entries.len(),
                max: MAX_VALIDATORS,
            });
        }

        let mut total: u128 = 0;
        let mut cumulative_power = Vec::with_capacity(entries.len());
        let mut validators = Vec::with_capacity(entries.len());
        for (index, entry) in entries.into_iter().enumerate() {
            if id_scheme.validator_id(&entry.public_key) != entry.id {
                return Err(ValidatorSetError::IdMismatch { index });
            }
            if entry.voting_power == VotingPower::ZERO {
                return Err(ValidatorSetError::ZeroPower { index });
            }
            if let Some(previous) = validators.last().map(|v: &Validator| v.id) {
                if entry.id == previous {
                    return Err(ValidatorSetError::DuplicateId { index });
                }
                if entry.id < previous {
                    return Err(ValidatorSetError::NotCanonicalOrder { index });
                }
            }
            // A u128 cannot overflow from summing fewer than 2^64 u64 values.
            total += u128::from(entry.voting_power.get());
            cumulative_power.push(total);
            validators.push(Validator {
                id: entry.id,
                public_key: entry.public_key,
                voting_power: entry.voting_power,
            });
        }

        let total_power = NonZeroU128::new(total).ok_or(ValidatorSetError::Empty)?;
        Ok(Self {
            epoch,
            validators: validators.into(),
            cumulative_power: cumulative_power.into(),
            total_power,
        })
    }

    pub fn epoch(&self) -> EpochNumber {
        self.epoch
    }

    pub fn len(&self) -> usize {
        self.validators.len()
    }

    pub fn is_empty(&self) -> bool {
        self.validators.is_empty()
    }

    pub fn validators(&self) -> &[Validator] {
        &self.validators
    }

    pub fn get(&self, index: usize) -> Option<&Validator> {
        self.validators.get(index)
    }

    pub fn index_of(&self, id: &ValidatorId) -> Option<usize> {
        self.validators.binary_search_by(|v| v.id.cmp(id)).ok()
    }

    pub fn total_power(&self) -> u128 {
        self.total_power.get()
    }

    pub fn quorum(&self) -> u128 {
        quorum_threshold(self.total_power)
    }

    pub fn weak_quorum(&self) -> u128 {
        weak_quorum_threshold(self.total_power)
    }

    /// Sums the power of `ids`, rejecting unknown and repeated validators.
    pub fn power_of(&self, ids: &[ValidatorId]) -> Result<u128, PowerError> {
        let mut seen = vec![false; self.validators.len()];
        let mut power: u128 = 0;
        for id in ids {
            let index = self.index_of(id).ok_or(PowerError::UnknownValidator(*id))?;
            if std::mem::replace(&mut seen[index], true) {
                return Err(PowerError::DuplicateValidator(*id));
            }
            power += u128::from(self.validators[index].voting_power.get());
        }
        Ok(power)
    }

    pub fn has_quorum(&self, ids: &[ValidatorId]) -> Result<bool, PowerError> {
        Ok(self.power_of(ids)? >= self.quorum())
    }

    /// Maps a point `r` in `[0, total_power)` to the validator whose stake
    /// interval contains it, in canonical order. Returns `None` if `r` is out of
    /// range.
    pub fn validator_at_power(&self, r: u128) -> Option<&Validator> {
        let index = self.cumulative_power.partition_point(|&c| c <= r);
        self.validators.get(index)
    }
}

impl Encode for ValidatorSet {
    fn encode(&self, out: &mut Vec<u8>) {
        self.epoch.encode(out);
        let entries: Vec<ValidatorEntry> = self
            .validators
            .iter()
            .map(|v| ValidatorEntry {
                id: v.id,
                public_key: v.public_key,
                voting_power: v.voting_power,
            })
            .collect();
        entries.encode(out);
    }
}

/// Validator IDs derived with a [`Hasher`](crate::scheme::Hasher), as
/// genesis derives them: `BLAKE3(ValidatorId domain, key)` (D-163). For
/// code that builds sets at run time without the crypto crate.
pub struct HashedIds<'a, H>(pub &'a H);

impl<H: crate::scheme::Hasher> ValidatorIdScheme for HashedIds<'_, H> {
    fn validator_id(&self, key: &PublicKeyBytes) -> ValidatorId {
        ValidatorId::new(
            self.0
                .digest(crate::domain::Domain::ValidatorId, key.as_bytes()),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::{DecodeLimits, decode_exact};
    use crate::primitives::Digest;

    /// Test scheme: the ID is the key bytes themselves.
    struct IdentityScheme;

    impl ValidatorIdScheme for IdentityScheme {
        fn validator_id(&self, key: &PublicKeyBytes) -> ValidatorId {
            ValidatorId::new(Digest::new(*key.as_bytes()))
        }
    }

    fn entry(byte: u8, power: u64) -> ValidatorEntry {
        let key = PublicKeyBytes::new([byte; 32]);
        ValidatorEntry {
            id: IdentityScheme.validator_id(&key),
            public_key: key,
            voting_power: VotingPower::new(power),
        }
    }

    fn set(entries: Vec<ValidatorEntry>) -> Result<ValidatorSet, ValidatorSetError> {
        ValidatorSet::try_new(EpochNumber::ZERO, entries, &IdentityScheme)
    }

    #[test]
    fn builds_weighted_set() {
        let s = set(vec![entry(1, 10), entry(2, 20), entry(3, 30), entry(4, 40)]).unwrap();
        assert_eq!(s.total_power(), 100);
        assert_eq!(s.quorum(), 67);
        assert_eq!(s.weak_quorum(), 34);
        assert_eq!(s.index_of(&entry(3, 0).id), Some(2));
    }

    #[test]
    fn rejects_invalid_entries() {
        assert_eq!(set(vec![]), Err(ValidatorSetError::Empty));
        assert_eq!(
            set(vec![entry(1, 1), entry(2, 0)]),
            Err(ValidatorSetError::ZeroPower { index: 1 })
        );
        assert_eq!(
            set(vec![entry(1, 1), entry(1, 1)]),
            Err(ValidatorSetError::DuplicateId { index: 1 })
        );
        assert_eq!(
            set(vec![entry(2, 1), entry(1, 1)]),
            Err(ValidatorSetError::NotCanonicalOrder { index: 1 })
        );

        let mut forged = entry(2, 1);
        forged.id = entry(9, 1).id;
        assert_eq!(
            set(vec![entry(1, 1), forged]),
            Err(ValidatorSetError::IdMismatch { index: 1 })
        );

        assert!(set((1..=128).map(|b| entry(b, 1)).collect()).is_ok());
        assert_eq!(
            set((1..=129).map(|b| entry(b, 1)).collect()),
            Err(ValidatorSetError::TooMany {
                count: 129,
                max: 128
            })
        );
    }

    /// The largest set: 128 validators at the largest power. The sum
    /// cannot overflow its u128 (128 · (2^64 − 1) < 2^71), and the
    /// thresholds and stake intervals hold at both ends.
    #[test]
    fn the_largest_set_at_the_largest_power_does_not_overflow() {
        let s = set((1..=128).map(|b| entry(b, u64::MAX)).collect()).unwrap();
        let max = u128::from(u64::MAX);
        assert_eq!(s.total_power(), 128 * max);
        assert_eq!(s.quorum(), 128 * max * 2 / 3 + 1);
        assert_eq!(s.weak_quorum(), 128 * max / 3 + 1);
        let first = s.validator_at_power(0).unwrap().id();
        assert_eq!(first, s.validators()[0].id());
        assert_eq!(s.validator_at_power(max - 1).unwrap().id(), first);
        assert_eq!(
            s.validator_at_power(max).unwrap().id(),
            s.validators()[1].id()
        );
        let last = s.validator_at_power(128 * max - 1).unwrap().id();
        assert_eq!(last, s.validators()[127].id());
        assert!(s.validator_at_power(128 * max).is_none());
        let all: Vec<_> = s.validators().iter().map(Validator::id).collect();
        assert_eq!(s.power_of(&all), Ok(128 * max));
        assert_eq!(s.has_quorum(&all[..86]), Ok(true));
        assert_eq!(s.has_quorum(&all[..85]), Ok(false));
    }

    #[test]
    fn power_points_map_to_stake_intervals() {
        let s = set(vec![entry(1, 10), entry(2, 20), entry(3, 30), entry(4, 40)]).unwrap();
        let owner = |r| s.validator_at_power(r).map(Validator::voting_power);
        for (r, power) in [
            (0, 10),
            (9, 10),
            (10, 20),
            (29, 20),
            (30, 30),
            (59, 30),
            (60, 40),
            (99, 40),
        ] {
            assert_eq!(owner(r), Some(VotingPower::new(power)), "r = {r}");
        }
        assert_eq!(owner(100), None);
    }

    #[test]
    fn power_counts_each_validator_once() {
        let s = set(vec![entry(1, 1), entry(2, 1), entry(3, 1), entry(4, 1)]).unwrap();
        let [a, b, c, _] = [1, 2, 3, 4].map(|byte| entry(byte, 0).id);
        assert_eq!(s.power_of(&[a, b, c]), Ok(3));
        assert_eq!(s.has_quorum(&[a, b, c]), Ok(true));
        assert_eq!(s.has_quorum(&[a, b]), Ok(false));
        assert_eq!(s.power_of(&[a, a]), Err(PowerError::DuplicateValidator(a)));
        let stranger = entry(9, 0).id;
        assert_eq!(
            s.power_of(&[stranger]),
            Err(PowerError::UnknownValidator(stranger))
        );
    }

    #[test]
    fn heavy_validator_cannot_be_outvoted_by_count() {
        let s = set(vec![entry(1, 1), entry(2, 1), entry(3, 1), entry(4, 97)]).unwrap();
        let light: Vec<_> = [1, 2, 3].map(|byte| entry(byte, 0).id).into();
        assert_eq!(s.has_quorum(&light), Ok(false));
    }

    #[test]
    fn encoding_round_trips_through_entries() {
        let s = set(vec![entry(1, 5), entry(2, 7)]).unwrap();
        let bytes = s.to_canonical_bytes();
        assert_eq!(bytes.len(), 8 + 4 + 2 * (32 + 32 + 8));

        let limits = DecodeLimits::new(0, 16);
        let mut reader = Reader::new(&bytes, limits);
        let epoch = EpochNumber::decode(&mut reader).unwrap();
        let entries = Vec::<ValidatorEntry>::decode(&mut reader).unwrap();
        reader.finish().unwrap();
        assert_eq!(set(entries).unwrap(), s);
        assert_eq!(epoch, EpochNumber::ZERO);
    }

    #[test]
    fn truncated_entry_is_rejected() {
        let bytes = entry(1, 5).to_canonical_bytes();
        let limits = DecodeLimits::new(0, 16);
        assert!(decode_exact::<ValidatorEntry>(&bytes[..bytes.len() - 1], limits).is_err());
    }
}
