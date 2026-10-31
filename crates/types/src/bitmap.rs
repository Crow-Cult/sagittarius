//! Certificate signer bitmap.

use std::fmt;

use crate::codec::{Decode, DecodeError, Encode, Reader};
use crate::validator::MAX_VALIDATORS;

/// Bit `i` (least significant is 0) marks the validator at canonical index `i`.
///
/// Decoding accepts any 128 bits; [`SignerBitmap::check_len`] rejects bits at or
/// above the validator set size, which verification always applies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SignerBitmap(u128);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BitmapError {
    /// Index at or above the set size (or above the 128-validator limit).
    OutOfRange {
        index: usize,
    },
    Duplicate {
        index: usize,
    },
}

impl fmt::Display for BitmapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfRange { index } => write!(f, "signer index {index} out of range"),
            Self::Duplicate { index } => write!(f, "signer index {index} repeated"),
        }
    }
}

impl std::error::Error for BitmapError {}

impl SignerBitmap {
    pub const EMPTY: Self = Self(0);

    /// Raw bits, unchecked; use [`SignerBitmap::try_new`] for a known set size.
    pub const fn from_bits(bits: u128) -> Self {
        Self(bits)
    }

    pub fn try_new(bits: u128, set_len: usize) -> Result<Self, BitmapError> {
        let bitmap = Self(bits);
        bitmap.check_len(set_len)?;
        Ok(bitmap)
    }

    /// Builds a bitmap from distinct indices below `set_len`.
    pub fn from_indices(
        indices: impl IntoIterator<Item = usize>,
        set_len: usize,
    ) -> Result<Self, BitmapError> {
        let mut bits = 0u128;
        for index in indices {
            if index >= set_len.min(MAX_VALIDATORS) {
                return Err(BitmapError::OutOfRange { index });
            }
            let bit = 1u128 << index;
            if bits & bit != 0 {
                return Err(BitmapError::Duplicate { index });
            }
            bits |= bit;
        }
        Ok(Self(bits))
    }

    pub const fn bits(self) -> u128 {
        self.0
    }

    /// Rejects any set bit at or above `set_len`, reporting the lowest one.
    pub fn check_len(self, set_len: usize) -> Result<(), BitmapError> {
        if set_len >= MAX_VALIDATORS {
            return Ok(());
        }
        let high = self.0 >> set_len;
        if high == 0 {
            Ok(())
        } else {
            Err(BitmapError::OutOfRange {
                index: set_len + high.trailing_zeros() as usize,
            })
        }
    }

    pub const fn count(self) -> u32 {
        self.0.count_ones()
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn contains(self, index: usize) -> bool {
        index < MAX_VALIDATORS && self.0 & (1u128 << index) != 0
    }

    /// Set indices in ascending order, which is the order of a certificate's
    /// signatures.
    pub fn iter(self) -> impl Iterator<Item = usize> {
        let mut rest = self.0;
        std::iter::from_fn(move || {
            if rest == 0 {
                return None;
            }
            let index = rest.trailing_zeros() as usize;
            rest &= rest - 1;
            Some(index)
        })
    }
}

impl Encode for SignerBitmap {
    fn encode(&self, out: &mut Vec<u8>) {
        self.0.encode(out);
    }
}

impl Decode for SignerBitmap {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        u128::decode(reader).map(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn rejects_bits_beyond_the_set() {
        assert_eq!(
            SignerBitmap::try_new(0b0111, 3).map(SignerBitmap::count),
            Ok(3)
        );
        assert_eq!(
            SignerBitmap::try_new(0b1011, 3),
            Err(BitmapError::OutOfRange { index: 3 })
        );
        assert_eq!(
            SignerBitmap::try_new(1 << 127, 127),
            Err(BitmapError::OutOfRange { index: 127 })
        );
        assert!(SignerBitmap::try_new(u128::MAX, 128).is_ok());
    }

    #[test]
    fn from_indices_rejects_duplicates_and_range() {
        assert_eq!(
            SignerBitmap::from_indices([2, 0], 4).map(SignerBitmap::bits),
            Ok(0b101)
        );
        assert_eq!(
            SignerBitmap::from_indices([1, 1], 4),
            Err(BitmapError::Duplicate { index: 1 })
        );
        assert_eq!(
            SignerBitmap::from_indices([4], 4),
            Err(BitmapError::OutOfRange { index: 4 })
        );
        assert_eq!(
            SignerBitmap::from_indices([128], 200),
            Err(BitmapError::OutOfRange { index: 128 })
        );
    }

    #[test]
    fn encodes_as_sixteen_big_endian_bytes() {
        let bytes = SignerBitmap::from_bits(1).to_canonical_bytes();
        assert_eq!(bytes.len(), 16);
        assert_eq!(bytes[15], 1);
    }

    proptest! {
        #[test]
        fn iter_is_ascending_and_matches_count(bits: u128) {
            let bitmap = SignerBitmap::from_bits(bits);
            let indices: Vec<_> = bitmap.iter().collect();
            prop_assert_eq!(indices.len(), bitmap.count() as usize);
            prop_assert!(indices.windows(2).all(|w| w[0] < w[1]));
            prop_assert!(indices.iter().all(|&i| bitmap.contains(i)));
            prop_assert_eq!(SignerBitmap::from_indices(indices, 128), Ok(bitmap));
        }
    }
}
