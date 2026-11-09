//! Transaction bodies (D-52): a canonical list of `Put` and `Delete`
//! operations on keys in the sender's own namespace.
//!
//! Encoding (canonical codec): `u32` operation count, then per operation a
//! tag byte, `0` = `Put(key, value)` and `1` = `Delete(key)`, with keys and
//! values as length-prefixed byte strings. Keys are 1 to `max_key` bytes,
//! values at most `max_value` bytes, and a body holds at most `max_ops`
//! operations. An empty body is valid: it only advances the nonce.

use sagittarius_types::{
    Decode, DecodeError, DecodeLimits, Encode, Reader, codec::encode_bytes, decode_exact,
};

/// Size bounds a body must satisfy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BodyLimits {
    pub max_ops: u32,
    pub max_key: u32,
    pub max_value: u32,
}

impl BodyLimits {
    /// 16 operations, 64-byte keys, 1 KiB values.
    pub const DEFAULT: Self = Self {
        max_ops: 16,
        max_key: 64,
        max_value: 1024,
    };
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    Put { key: Vec<u8>, value: Vec<u8> },
    Delete { key: Vec<u8> },
}

impl Op {
    pub fn key(&self) -> &[u8] {
        match self {
            Self::Put { key, .. } | Self::Delete { key } => key,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Body {
    pub ops: Vec<Op>,
}

impl Body {
    pub fn new(ops: Vec<Op>) -> Self {
        Self { ops }
    }

    /// Decodes and checks every bound; exactly one encoding is accepted.
    pub fn decode(bytes: &[u8], limits: &BodyLimits) -> Result<Self, DecodeError> {
        let codec = DecodeLimits::new(limits.max_key.max(limits.max_value), limits.max_ops);
        let body: Self = decode_exact(bytes, codec)?;
        for op in &body.ops {
            let key = op.key().len();
            if key == 0 || key > limits.max_key as usize {
                return Err(DecodeError::Invalid("key length out of bounds"));
            }
            if let Op::Put { value, .. } = op
                && value.len() > limits.max_value as usize
            {
                return Err(DecodeError::Invalid("value too long"));
            }
        }
        Ok(body)
    }
}

impl Encode for Op {
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Self::Put { key, value } => {
                out.push(0);
                encode_bytes(key, out);
                encode_bytes(value, out);
            }
            Self::Delete { key } => {
                out.push(1);
                encode_bytes(key, out);
            }
        }
    }
}

impl Decode for Op {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        match u8::decode(reader)? {
            0 => Ok(Self::Put {
                key: reader.bytes()?.to_vec(),
                value: reader.bytes()?.to_vec(),
            }),
            1 => Ok(Self::Delete {
                key: reader.bytes()?.to_vec(),
            }),
            tag => Err(DecodeError::InvalidTag {
                type_name: "Op",
                tag,
            }),
        }
    }
}

impl Encode for Body {
    fn encode(&self, out: &mut Vec<u8>) {
        let len = u32::try_from(self.ops.len()).unwrap_or(u32::MAX);
        len.encode(out);
        for op in &self.ops {
            op.encode(out);
        }
    }
}

impl Decode for Body {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let n = reader.seq_len()?;
        let mut ops = Vec::with_capacity(n);
        for _ in 0..n {
            ops.push(Op::decode(reader)?);
        }
        Ok(Self { ops })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn put(k: &[u8], v: &[u8]) -> Op {
        Op::Put {
            key: k.to_vec(),
            value: v.to_vec(),
        }
    }

    #[test]
    fn encoding_is_fixed() {
        let body = Body::new(vec![put(b"a", b"xy"), Op::Delete { key: b"b".to_vec() }]);
        let bytes = body.to_canonical_bytes();
        assert_eq!(
            bytes,
            [
                0, 0, 0, 2, // two ops
                0, 0, 0, 0, 1, b'a', 0, 0, 0, 2, b'x', b'y', // Put
                1, 0, 0, 0, 1, b'b', // Delete
            ]
        );
        assert_eq!(Body::decode(&bytes, &BodyLimits::DEFAULT), Ok(body));
        assert_eq!(
            Body::decode(&[0, 0, 0, 0], &BodyLimits::DEFAULT),
            Ok(Body::default())
        );
    }

    #[test]
    fn bounds_and_malformed_input_are_rejected() {
        let limits = BodyLimits {
            max_ops: 2,
            max_key: 4,
            max_value: 3,
        };
        let enc = |ops: Vec<Op>| Body::new(ops).to_canonical_bytes();
        for bad in [
            enc(vec![put(b"", b"")]),
            enc(vec![put(b"12345", b"")]),
            enc(vec![put(b"k", b"1234")]),
            enc(vec![put(b"a", b""), put(b"b", b""), put(b"c", b"")]),
            vec![0, 0, 0, 1, 2, 0, 0, 0, 1, b'k'],
            vec![0, 0, 0, 1],
            [enc(vec![put(b"k", b"v")]), vec![0]].concat(),
            vec![],
        ] {
            assert!(Body::decode(&bad, &limits).is_err(), "{bad:?}");
        }
    }

    proptest! {
        #[test]
        fn decode_inverts_encode(ops in prop::collection::vec(
            (any::<bool>(), prop::collection::vec(any::<u8>(), 1..8), prop::collection::vec(any::<u8>(), 0..8)),
            0..6,
        )) {
            let body = Body::new(ops.into_iter().map(|(p, key, value)| {
                if p { Op::Put { key, value } } else { Op::Delete { key } }
            }).collect());
            let bytes = body.to_canonical_bytes();
            prop_assert_eq!(Body::decode(&bytes, &BodyLimits::DEFAULT), Ok(body));
        }

        #[test]
        fn arbitrary_bytes_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..64)) {
            if let Ok(body) = Body::decode(&bytes, &BodyLimits::DEFAULT) {
                prop_assert_eq!(body.to_canonical_bytes(), bytes);
            }
        }
    }
}
