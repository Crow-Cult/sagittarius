//! Canonical binary encoding.
//!
//! Every value has exactly one encoding:
//!
//! - integers are fixed-width big-endian;
//! - `bool` is `0x00` or `0x01`;
//! - `Option` and enums use a one-byte tag, and unknown tags are rejected;
//! - byte strings and sequences carry a `u32` big-endian length prefix;
//! - fixed-size arrays are written raw;
//! - struct fields are written in declaration order.
//!
//! Decoding checks every length against [`DecodeLimits`] and against the bytes
//! remaining in the input before allocating, and [`decode_exact`] rejects
//! trailing bytes. Canonical ordering inside sequences (for example sorted
//! validator IDs) is enforced by the validated constructors, not by the codec.

use std::fmt;

/// Upper bounds applied while decoding untrusted input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecodeLimits {
    /// Maximum length of a single length-prefixed byte string.
    pub max_bytes_len: u32,
    /// Maximum element count of a single length-prefixed sequence.
    pub max_seq_len: u32,
}

impl DecodeLimits {
    pub const fn new(max_bytes_len: u32, max_seq_len: u32) -> Self {
        Self {
            max_bytes_len,
            max_seq_len,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecodeError {
    UnexpectedEnd { needed: usize, remaining: usize },
    TrailingBytes { remaining: usize },
    LengthLimit { len: u32, max: u32 },
    InvalidBool(u8),
    InvalidTag { type_name: &'static str, tag: u8 },
    Invalid(&'static str),
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnexpectedEnd { needed, remaining } => {
                write!(
                    f,
                    "unexpected end of input: needed {needed} bytes, {remaining} remaining"
                )
            }
            Self::TrailingBytes { remaining } => write!(f, "{remaining} trailing bytes"),
            Self::LengthLimit { len, max } => write!(f, "length {len} exceeds limit {max}"),
            Self::InvalidBool(b) => write!(f, "invalid bool byte {b:#04x}"),
            Self::InvalidTag { type_name, tag } => write!(f, "invalid {type_name} tag {tag}"),
            Self::Invalid(reason) => write!(f, "invalid value: {reason}"),
        }
    }
}

impl std::error::Error for DecodeError {}

pub trait Encode {
    fn encode(&self, out: &mut Vec<u8>);

    fn to_canonical_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.encode(&mut out);
        out
    }
}

/// Implementations must consume at least one byte, so that a sequence length
/// bounded by the remaining input also bounds allocation.
pub trait Decode: Sized {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError>;
}

/// Decodes one value and rejects any trailing bytes.
pub fn decode_exact<T: Decode>(bytes: &[u8], limits: DecodeLimits) -> Result<T, DecodeError> {
    let mut reader = Reader::new(bytes, limits);
    let value = T::decode(&mut reader)?;
    reader.finish()?;
    Ok(value)
}

pub struct Reader<'a> {
    bytes: &'a [u8],
    limits: DecodeLimits,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8], limits: DecodeLimits) -> Self {
        Self { bytes, limits }
    }

    pub fn remaining(&self) -> usize {
        self.bytes.len()
    }

    pub fn limits(&self) -> DecodeLimits {
        self.limits
    }

    pub fn finish(self) -> Result<(), DecodeError> {
        if self.bytes.is_empty() {
            Ok(())
        } else {
            Err(DecodeError::TrailingBytes {
                remaining: self.bytes.len(),
            })
        }
    }

    pub fn take(&mut self, n: usize) -> Result<&'a [u8], DecodeError> {
        if n > self.bytes.len() {
            return Err(DecodeError::UnexpectedEnd {
                needed: n,
                remaining: self.bytes.len(),
            });
        }
        let (head, tail) = self.bytes.split_at(n);
        self.bytes = tail;
        Ok(head)
    }

    pub fn take_array<const N: usize>(&mut self) -> Result<[u8; N], DecodeError> {
        let mut array = [0u8; N];
        array.copy_from_slice(self.take(N)?);
        Ok(array)
    }

    /// Reads a length-prefixed byte string bounded by `max_bytes_len`.
    pub fn bytes(&mut self) -> Result<&'a [u8], DecodeError> {
        let len = self.length(self.limits.max_bytes_len)?;
        self.take(len)
    }

    /// Reads a sequence length bounded by `max_seq_len` and by the remaining input.
    pub fn seq_len(&mut self) -> Result<usize, DecodeError> {
        let len = self.length(self.limits.max_seq_len)?;
        if len > self.bytes.len() {
            return Err(DecodeError::UnexpectedEnd {
                needed: len,
                remaining: self.bytes.len(),
            });
        }
        Ok(len)
    }

    fn length(&mut self, max: u32) -> Result<usize, DecodeError> {
        let len = u32::decode(self)?;
        if len > max {
            return Err(DecodeError::LengthLimit { len, max });
        }
        usize::try_from(len).map_err(|_| DecodeError::Invalid("length exceeds address space"))
    }
}

/// Writes a length-prefixed byte string.
///
/// # Panics
///
/// Panics if `bytes` is longer than `u32::MAX`; callers encode only bounded values.
pub fn encode_bytes(bytes: &[u8], out: &mut Vec<u8>) {
    encode_len(bytes.len(), out);
    out.extend_from_slice(bytes);
}

fn encode_len(len: usize, out: &mut Vec<u8>) {
    let len = u32::try_from(len).expect("canonical lengths are bounded by u32::MAX");
    len.encode(out);
}

macro_rules! impl_codec_for_uint {
    ($($ty:ty),*) => {$(
        impl Encode for $ty {
            fn encode(&self, out: &mut Vec<u8>) {
                out.extend_from_slice(&self.to_be_bytes());
            }
        }

        impl Decode for $ty {
            fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
                reader.take_array().map(<$ty>::from_be_bytes)
            }
        }
    )*};
}

impl_codec_for_uint!(u8, u16, u32, u64, u128);

impl Encode for bool {
    fn encode(&self, out: &mut Vec<u8>) {
        out.push(u8::from(*self));
    }
}

impl Decode for bool {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        match u8::decode(reader)? {
            0 => Ok(false),
            1 => Ok(true),
            other => Err(DecodeError::InvalidBool(other)),
        }
    }
}

impl<const N: usize> Encode for [u8; N] {
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(self);
    }
}

impl<const N: usize> Decode for [u8; N] {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        reader.take_array()
    }
}

impl<T: Encode> Encode for Option<T> {
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            None => out.push(0),
            Some(value) => {
                out.push(1);
                value.encode(out);
            }
        }
    }
}

impl<T: Decode> Decode for Option<T> {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        match u8::decode(reader)? {
            0 => Ok(None),
            1 => T::decode(reader).map(Some),
            tag => Err(DecodeError::InvalidTag {
                type_name: "Option",
                tag,
            }),
        }
    }
}

impl<T: Encode> Encode for Vec<T> {
    fn encode(&self, out: &mut Vec<u8>) {
        encode_len(self.len(), out);
        for item in self {
            item.encode(out);
        }
    }
}

impl<T: Decode> Decode for Vec<T> {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let len = reader.seq_len()?;
        let mut items = Vec::with_capacity(len);
        for _ in 0..len {
            items.push(T::decode(reader)?);
        }
        Ok(items)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const LIMITS: DecodeLimits = DecodeLimits::new(1024, 64);

    #[test]
    fn integers_are_big_endian_fixed_width() {
        assert_eq!(0x0102_u16.to_canonical_bytes(), [0x01, 0x02]);
        assert_eq!(1_u64.to_canonical_bytes(), [0, 0, 0, 0, 0, 0, 0, 1]);
        assert_eq!(u128::MAX.to_canonical_bytes(), [0xff; 16]);
    }

    #[test]
    fn rejects_trailing_bytes() {
        assert_eq!(
            decode_exact::<u16>(&[0, 1, 2], LIMITS),
            Err(DecodeError::TrailingBytes { remaining: 1 })
        );
    }

    #[test]
    fn rejects_truncated_input() {
        assert_eq!(
            decode_exact::<u32>(&[0, 1], LIMITS),
            Err(DecodeError::UnexpectedEnd {
                needed: 4,
                remaining: 2
            })
        );
    }

    #[test]
    fn bool_accepts_only_zero_and_one() {
        assert_eq!(decode_exact::<bool>(&[0], LIMITS), Ok(false));
        assert_eq!(decode_exact::<bool>(&[1], LIMITS), Ok(true));
        assert_eq!(
            decode_exact::<bool>(&[2], LIMITS),
            Err(DecodeError::InvalidBool(2))
        );
    }

    #[test]
    fn option_rejects_unknown_tag() {
        assert_eq!(
            decode_exact::<Option<u8>>(&[2, 0], LIMITS),
            Err(DecodeError::InvalidTag {
                type_name: "Option",
                tag: 2
            })
        );
    }

    #[test]
    fn sequence_length_is_checked_before_allocation() {
        let mut huge = Vec::new();
        u32::MAX.encode(&mut huge);
        assert_eq!(
            decode_exact::<Vec<u8>>(&huge, LIMITS),
            Err(DecodeError::LengthLimit {
                len: u32::MAX,
                max: 64
            })
        );

        let mut short = Vec::new();
        10_u32.encode(&mut short);
        short.extend_from_slice(&[0; 3]);
        assert_eq!(
            decode_exact::<Vec<u8>>(&short, LIMITS),
            Err(DecodeError::UnexpectedEnd {
                needed: 10,
                remaining: 3
            })
        );
    }

    #[test]
    fn byte_strings_respect_their_own_limit() {
        let mut out = Vec::new();
        encode_bytes(&[7; 5], &mut out);
        let mut reader = Reader::new(&out, DecodeLimits::new(4, 64));
        assert_eq!(
            reader.bytes(),
            Err(DecodeError::LengthLimit { len: 5, max: 4 })
        );
    }

    proptest! {
        #[test]
        fn round_trips(value: (u8, u16, u32, u64, u128, bool, Option<u64>, Vec<u32>)) {
            prop_assume!(value.7.len() <= 64);
            let mut out = Vec::new();
            value.0.encode(&mut out);
            value.1.encode(&mut out);
            value.2.encode(&mut out);
            value.3.encode(&mut out);
            value.4.encode(&mut out);
            value.5.encode(&mut out);
            value.6.encode(&mut out);
            value.7.encode(&mut out);

            let mut reader = Reader::new(&out, LIMITS);
            prop_assert_eq!(u8::decode(&mut reader)?, value.0);
            prop_assert_eq!(u16::decode(&mut reader)?, value.1);
            prop_assert_eq!(u32::decode(&mut reader)?, value.2);
            prop_assert_eq!(u64::decode(&mut reader)?, value.3);
            prop_assert_eq!(u128::decode(&mut reader)?, value.4);
            prop_assert_eq!(bool::decode(&mut reader)?, value.5);
            prop_assert_eq!(Option::<u64>::decode(&mut reader)?, value.6);
            prop_assert_eq!(Vec::<u32>::decode(&mut reader)?, value.7);
            prop_assert!(reader.finish().is_ok());
        }

        #[test]
        fn decoding_arbitrary_bytes_never_panics(bytes: Vec<u8>) {
            let _ = decode_exact::<Vec<Option<u64>>>(&bytes, LIMITS);
        }
    }
}
