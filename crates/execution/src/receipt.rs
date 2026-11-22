//! Receipts (D-52): one per payload entry, in payload order.
//!
//! Encoding: a tag byte, `0` applied, `1` stale nonce, `2` gapped nonce,
//! `3` bad signature, `4` malformed, `5` set change; stale and gapped carry
//! the expected and received nonces as `u64`, a set change its
//! [`SetChangeOutcome`] (D-162).

use sagittarius_types::{Decode, DecodeError, DecodeLimits, Encode, Reader, decode_exact};

use crate::system::SetChangeOutcome;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Receipt {
    /// Every operation took effect and the sender's nonce advanced.
    Applied,
    /// The nonce was already used (this covers duplicates).
    StaleNonce {
        expected: u64,
        got: u64,
    },
    /// The nonce skips ahead; the transaction is dropped, not queued.
    GappedNonce {
        expected: u64,
        got: u64,
    },
    BadSignature,
    /// The entry is not a transaction, is too large, or its correctly signed
    /// and sequenced body is not a valid body (the nonce still advances).
    Malformed,
    /// A set-change entry (D-149), version 2: accepted or why not.
    SetChange(SetChangeOutcome),
}

impl Receipt {
    /// A short name for reports and tallies.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Applied => "applied",
            Self::StaleNonce { .. } => "stale",
            Self::GappedNonce { .. } => "gapped",
            Self::BadSignature => "bad-signature",
            Self::Malformed => "malformed",
            Self::SetChange(_) => "set-change",
        }
    }

    pub fn to_bytes(self) -> Vec<u8> {
        self.to_canonical_bytes()
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, DecodeError> {
        decode_exact(bytes, DecodeLimits::new(0, 0))
    }
}

impl Encode for Receipt {
    fn encode(&self, out: &mut Vec<u8>) {
        match *self {
            Self::Applied => out.push(0),
            Self::StaleNonce { expected, got } => {
                out.push(1);
                expected.encode(out);
                got.encode(out);
            }
            Self::GappedNonce { expected, got } => {
                out.push(2);
                expected.encode(out);
                got.encode(out);
            }
            Self::BadSignature => out.push(3),
            Self::Malformed => out.push(4),
            Self::SetChange(outcome) => {
                out.push(5);
                outcome.encode(out);
            }
        }
    }
}

impl Decode for Receipt {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        Ok(match u8::decode(reader)? {
            0 => Self::Applied,
            1 => Self::StaleNonce {
                expected: u64::decode(reader)?,
                got: u64::decode(reader)?,
            },
            2 => Self::GappedNonce {
                expected: u64::decode(reader)?,
                got: u64::decode(reader)?,
            },
            3 => Self::BadSignature,
            4 => Self::Malformed,
            5 => Self::SetChange(SetChangeOutcome::decode(reader)?),
            tag => {
                return Err(DecodeError::InvalidTag {
                    type_name: "Receipt",
                    tag,
                });
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn receipts_round_trip_and_unknown_tags_fail() {
        for r in [
            Receipt::Applied,
            Receipt::StaleNonce {
                expected: 3,
                got: 1,
            },
            Receipt::GappedNonce {
                expected: 3,
                got: 9,
            },
            Receipt::BadSignature,
            Receipt::Malformed,
            Receipt::SetChange(SetChangeOutcome::Pending),
            Receipt::SetChange(SetChangeOutcome::BadSignature),
        ] {
            assert_eq!(Receipt::from_bytes(&r.to_bytes()), Ok(r));
        }
        assert_eq!(
            Receipt::StaleNonce {
                expected: 2,
                got: 1
            }
            .to_bytes(),
            [1, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 1]
        );
        assert_eq!(
            Receipt::SetChange(SetChangeOutcome::NoQuorum).to_bytes(),
            [5, 4]
        );
        assert!(Receipt::from_bytes(&[5]).is_err());
        assert!(Receipt::from_bytes(&[5, 6]).is_err());
        assert!(Receipt::from_bytes(&[6]).is_err());
        assert!(Receipt::from_bytes(&[0, 0]).is_err());
        assert!(Receipt::from_bytes(&[1, 0]).is_err());
    }
}
