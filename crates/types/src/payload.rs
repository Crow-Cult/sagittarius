//! Inline block payloads (decision D-18).

use std::fmt;

use crate::codec::{Decode, DecodeError, Encode, Reader, encode_bytes};
use crate::domain::Domain;
use crate::params::{DecodeWith, ProtocolLimits, Wire, bounded_len};
use crate::primitives::PayloadHash;
use crate::scheme::Hasher;

/// Ordered opaque transactions, as received or built. Consensus never parses
/// the entries; their format belongs to execution.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Payload {
    pub transactions: Vec<Vec<u8>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PayloadError {
    TooManyTransactions { count: usize, max: u32 },
    TransactionTooLarge { index: usize, len: usize, max: u32 },
    TooManyBytes { total: u64, max: u32 },
}

impl fmt::Display for PayloadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooManyTransactions { count, max } => {
                write!(f, "{count} transactions exceeds limit {max}")
            }
            Self::TransactionTooLarge { index, len, max } => {
                write!(f, "transaction {index}: {len} bytes exceeds limit {max}")
            }
            Self::TooManyBytes { total, max } => {
                write!(f, "payload of {total} bytes exceeds limit {max}")
            }
        }
    }
}

impl std::error::Error for PayloadError {}

impl Payload {
    pub fn new(transactions: Vec<Vec<u8>>) -> Self {
        Self { transactions }
    }

    /// Sum of transaction lengths, which `max_payload_bytes` bounds.
    pub fn total_bytes(&self) -> u64 {
        self.transactions.iter().map(|tx| tx.len() as u64).sum()
    }

    pub fn validate(self, limits: &ProtocolLimits) -> Result<InlinePayload, PayloadError> {
        if self.transactions.len() > limits.max_block_txs as usize {
            return Err(PayloadError::TooManyTransactions {
                count: self.transactions.len(),
                max: limits.max_block_txs,
            });
        }
        for (index, tx) in self.transactions.iter().enumerate() {
            if tx.len() > limits.max_tx_bytes as usize {
                return Err(PayloadError::TransactionTooLarge {
                    index,
                    len: tx.len(),
                    max: limits.max_tx_bytes,
                });
            }
        }
        let total = self.total_bytes();
        if total > u64::from(limits.max_payload_bytes) {
            return Err(PayloadError::TooManyBytes {
                total,
                max: limits.max_payload_bytes,
            });
        }
        Ok(InlinePayload(self))
    }

    pub fn hash(&self, hasher: &impl Hasher) -> PayloadHash {
        PayloadHash::new(hasher.digest(Domain::Payload, &self.to_canonical_bytes()))
    }
}

impl Encode for Payload {
    fn encode(&self, out: &mut Vec<u8>) {
        let count = u32::try_from(self.transactions.len())
            .expect("canonical lengths are bounded by u32::MAX");
        count.encode(out);
        for tx in &self.transactions {
            encode_bytes(tx, out);
        }
    }
}

impl DecodeWith for Payload {
    /// Checks the count, each entry, and the running total against `limits`
    /// before copying any entry.
    fn decode_with(reader: &mut Reader<'_>, wire: &Wire) -> Result<Self, DecodeError> {
        let limits = wire.limits();
        let count = bounded_len(reader, limits.max_block_txs)?;
        let mut transactions = Vec::with_capacity(count);
        let mut total: u64 = 0;
        for _ in 0..count {
            let len = u32::decode(reader)?;
            if len > limits.max_tx_bytes {
                return Err(DecodeError::LengthLimit {
                    len,
                    max: limits.max_tx_bytes,
                });
            }
            total += u64::from(len);
            if total > u64::from(limits.max_payload_bytes) {
                return Err(DecodeError::Invalid("payload exceeds max_payload_bytes"));
            }
            transactions.push(reader.take(len as usize)?.to_vec());
        }
        Ok(Self { transactions })
    }
}

/// A payload within the genesis limits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlinePayload(Payload);

impl InlinePayload {
    pub fn payload(&self) -> &Payload {
        &self.0
    }

    pub fn transactions(&self) -> &[Vec<u8>] {
        &self.0.transactions
    }

    pub fn into_payload(self) -> Payload {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::decode_exact_with;

    fn limits(max_tx_bytes: u32, max_block_txs: u32, max_payload_bytes: u32) -> ProtocolLimits {
        ProtocolLimits {
            max_tx_bytes,
            max_block_txs,
            max_payload_bytes,
            max_sync_blocks: 1,
        }
    }

    #[test]
    fn encodes_count_then_length_prefixed_entries() {
        let payload = Payload::new(vec![vec![1, 2], vec![]]);
        assert_eq!(
            payload.to_canonical_bytes(),
            [0, 0, 0, 2, 0, 0, 0, 2, 1, 2, 0, 0, 0, 0]
        );
        assert_eq!(
            decode_exact_with::<Payload>(
                &payload.to_canonical_bytes(),
                &Wire::new(0, limits(2, 2, 2))
            ),
            Ok(payload)
        );
    }

    #[test]
    fn validation_enforces_each_limit_at_the_boundary() {
        let payload = |txs: &[usize]| Payload::new(txs.iter().map(|&n| vec![0; n]).collect());
        let l = limits(4, 2, 6);
        assert!(payload(&[4, 2]).validate(&l).is_ok());
        assert_eq!(
            payload(&[1, 1, 1]).validate(&l),
            Err(PayloadError::TooManyTransactions { count: 3, max: 2 })
        );
        assert_eq!(
            payload(&[5]).validate(&l),
            Err(PayloadError::TransactionTooLarge {
                index: 0,
                len: 5,
                max: 4
            })
        );
        assert_eq!(
            payload(&[4, 3]).validate(&l),
            Err(PayloadError::TooManyBytes { total: 7, max: 6 })
        );
    }

    #[test]
    fn decoding_rejects_oversized_input_before_copying() {
        let l = limits(4, 2, 6);
        let decode = |bytes: &[u8]| decode_exact_with::<Payload>(bytes, &Wire::new(0, l));

        // Claimed count above max_block_txs; no entry bytes present.
        assert_eq!(
            decode(&[0, 0, 0, 3]),
            Err(DecodeError::LengthLimit { len: 3, max: 2 })
        );
        // Claimed entry length above max_tx_bytes.
        assert_eq!(
            decode(&[0, 0, 0, 1, 0xff, 0xff, 0xff, 0xff]),
            Err(DecodeError::LengthLimit {
                len: u32::MAX,
                max: 4
            })
        );
        // Entries within max_tx_bytes whose total exceeds max_payload_bytes.
        let over = Payload::new(vec![vec![0; 4], vec![0; 4]]).to_canonical_bytes();
        assert_eq!(
            decode(&over),
            Err(DecodeError::Invalid("payload exceeds max_payload_bytes"))
        );
    }
}
