//! Fixed-size identifiers and logical counters.

use std::fmt;

use crate::codec::{Decode, DecodeError, Encode, Reader};

macro_rules! counter {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(u64);

        impl $name {
            pub const ZERO: Self = Self(0);

            pub const fn new(value: u64) -> Self {
                Self(value)
            }

            pub const fn get(self) -> u64 {
                self.0
            }

            pub const fn checked_next(self) -> Option<Self> {
                match self.0.checked_add(1) {
                    Some(next) => Some(Self(next)),
                    None => None,
                }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(f)
            }
        }

        impl Encode for $name {
            fn encode(&self, out: &mut Vec<u8>) {
                self.0.encode(out);
            }
        }

        impl Decode for $name {
            fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
                u64::decode(reader).map(Self)
            }
        }
    };
}

counter!(
    /// Validator-set epoch. The MVP accepts only epoch zero.
    EpochNumber
);
counter!(
    /// Milliseconds since the Unix epoch: a block's proposer time (D-138) and
    /// the clock readings the runtime hands the reducer.
    Millis
);
counter!(
    /// Logical consensus view. Views can fail, so a round is not a height.
    Round
);
counter!(
    /// Distance from genesis along a block's ancestry; genesis is zero.
    Height
);
counter!(
    /// Voting weight of one validator. Totals are summed as `u128`.
    VotingPower
);
counter!(
    /// Correlates a block fetch effect with its completion.
    FetchId
);
counter!(
    /// Correlates a payload or sync request with its response.
    RequestId
);
counter!(
    /// Identifies one armed timer; a stale expiry carries an old ID.
    TimerId
);
counter!(
    /// Identifies one pending safety intent (vote, timeout, or proposal).
    IntentId
);
counter!(
    /// Identifies one finality batch handed to storage and execution.
    CommitId
);
counter!(
    /// Identifies any asynchronous effect, for failure reporting.
    EffectId
);
counter!(
    /// Position of an acknowledged record in the safety journal.
    JournalSequence
);

macro_rules! fixed_bytes {
    ($(#[$meta:meta])* $name:ident, $len:expr) => {
        $(#[$meta])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name([u8; $len]);

        impl $name {
            pub const LEN: usize = $len;

            pub const fn new(bytes: [u8; $len]) -> Self {
                Self(bytes)
            }

            pub const fn as_bytes(&self) -> &[u8; $len] {
                &self.0
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({})", stringify!($name), Hex(&self.0))
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                Hex(&self.0).fmt(f)
            }
        }

        impl Encode for $name {
            fn encode(&self, out: &mut Vec<u8>) {
                self.0.encode(out);
            }
        }

        impl Decode for $name {
            fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
                reader.take_array().map(Self)
            }
        }
    };
}

fixed_bytes!(
    /// 32-byte output of the protocol hash function.
    Digest,
    32
);
fixed_bytes!(
    /// Encoded consensus public key. Not validated; see `sagittarius-crypto`.
    PublicKeyBytes,
    32
);
fixed_bytes!(
    /// Encoded signature. Not validated; see `sagittarius-crypto`.
    SignatureBytes,
    64
);

/// Digests with distinct meanings get distinct types so they cannot be swapped.
macro_rules! digest_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(Digest);

        impl $name {
            pub const fn new(digest: Digest) -> Self {
                Self(digest)
            }

            pub const fn digest(&self) -> &Digest {
                &self.0
            }

            pub const fn as_bytes(&self) -> &[u8; 32] {
                self.0.as_bytes()
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({})", stringify!($name), Hex(self.0.as_bytes()))
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(f)
            }
        }

        impl Encode for $name {
            fn encode(&self, out: &mut Vec<u8>) {
                self.0.encode(out);
            }
        }

        impl Decode for $name {
            fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
                Digest::decode(reader).map(Self)
            }
        }
    };
}

digest_id!(
    /// Domain-separated hash of a validator's consensus public key.
    ValidatorId
);
digest_id!(
    /// Hash of the canonical genesis configuration; also the config hash.
    ChainId
);
digest_id!(
    /// Hash of the protocol context and a canonical block header.
    BlockId
);
digest_id!(
    /// Hash of a canonical payload.
    PayloadHash
);
digest_id!(
    /// Domain-separated hash of an account's public key.
    AccountId
);
digest_id!(
    /// Hash of the protocol context and a transaction's signed fields.
    TxId
);

struct Hex<'a>(&'a [u8]);

impl fmt::Display for Hex<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counters_do_not_wrap() {
        assert_eq!(Round::new(u64::MAX).checked_next(), None);
        assert_eq!(Round::new(1).checked_next(), Some(Round::new(2)));
    }

    #[test]
    fn digest_displays_as_lowercase_hex() {
        let mut bytes = [0u8; 32];
        bytes[0] = 0xab;
        bytes[31] = 0x01;
        let shown = Digest::new(bytes).to_string();
        assert_eq!(shown.len(), 64);
        assert!(shown.starts_with("ab00"));
        assert!(shown.ends_with("01"));
    }
}
