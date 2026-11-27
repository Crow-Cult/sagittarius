//! Genesis-bound protocol parameters: resource limits and view timing.

use std::fmt;

use crate::codec::{Decode, DecodeError, DecodeLimits, Encode, Reader};
use crate::primitives::Height;
use crate::validator::MAX_VALIDATORS;

/// Resource limits applied while decoding and validating untrusted data.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ProtocolLimits {
    /// Encoded size of one transaction.
    pub max_tx_bytes: u32,
    /// Transactions in one block payload.
    pub max_block_txs: u32,
    /// Sum of transaction sizes in one block payload.
    pub max_payload_bytes: u32,
    /// Blocks requested in, or returned by, one sync exchange.
    pub max_sync_blocks: u32,
}

impl ProtocolLimits {
    /// Decision D-31 defaults.
    pub const DEFAULT: Self = Self {
        max_tx_bytes: 64 * 1024,
        max_block_txs: 10_000,
        max_payload_bytes: 4 * 1024 * 1024,
        max_sync_blocks: 64,
    };

    /// Protocol version 0 upper bounds on each limit.
    pub const MAXIMA: Self = Self {
        max_tx_bytes: 64 * 1024 * 1024,
        max_block_txs: 1 << 20,
        max_payload_bytes: 64 * 1024 * 1024,
        max_sync_blocks: 1024,
    };

    pub fn validate(&self) -> Result<(), LimitsError> {
        let fields = [
            ("max_tx_bytes", self.max_tx_bytes, Self::MAXIMA.max_tx_bytes),
            (
                "max_block_txs",
                self.max_block_txs,
                Self::MAXIMA.max_block_txs,
            ),
            (
                "max_payload_bytes",
                self.max_payload_bytes,
                Self::MAXIMA.max_payload_bytes,
            ),
            (
                "max_sync_blocks",
                self.max_sync_blocks,
                Self::MAXIMA.max_sync_blocks,
            ),
        ];
        for (field, value, max) in fields {
            if value == 0 {
                return Err(LimitsError::Zero { field });
            }
            if value > max {
                return Err(LimitsError::AboveMaximum { field, value, max });
            }
        }
        if self.max_tx_bytes > self.max_payload_bytes {
            return Err(LimitsError::TxLargerThanPayload);
        }
        Ok(())
    }

    /// Largest encoded quorum certificate: epoch, view, block ID, the
    /// 16-byte signer bitmap, the proof tag, and one signature per validator.
    pub const MAX_QC_BYTES: u64 = 8 + 8 + 32 + 16 + 1 + 64 * MAX_VALIDATORS as u64;

    /// Largest encoded block: the header with a QC justify, and the payload
    /// with every entry's length prefix.
    pub fn max_block_bytes(&self) -> u64 {
        // Version 2 adds the 8-byte timestamp; the cap covers every version.
        let header = 32 + 8 + 8 + 8 + 8 + 32 + 32 + 1 + Self::MAX_QC_BYTES;
        let payload = 4 + 4 * u64::from(self.max_block_txs) + u64::from(self.max_payload_bytes);
        header + payload
    }

    /// Cap on one encoded sync response (D-76): 16 MiB, or two maximal
    /// blocks and a QC if that is more, so a committed range (a tip and its
    /// child) always fits. Responders return fewer blocks to stay under it.
    pub fn max_sync_response_bytes(&self) -> u64 {
        let envelope = 8 + 4 + 1 + Self::MAX_QC_BYTES;
        (16 * 1024 * 1024).max(2 * self.max_block_bytes() + envelope)
    }

    /// Codec-level bounds for readers of consensus messages. Message decoders
    /// apply the tighter per-field limits on top.
    pub fn decode_limits(&self) -> DecodeLimits {
        let validators = u32::try_from(MAX_VALIDATORS).unwrap_or(u32::MAX);
        DecodeLimits::new(
            self.max_tx_bytes,
            self.max_block_txs.max(self.max_sync_blocks).max(validators),
        )
    }
}

impl Default for ProtocolLimits {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl Encode for ProtocolLimits {
    fn encode(&self, out: &mut Vec<u8>) {
        self.max_tx_bytes.encode(out);
        self.max_block_txs.encode(out);
        self.max_payload_bytes.encode(out);
        self.max_sync_blocks.encode(out);
    }
}

impl Decode for ProtocolLimits {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            max_tx_bytes: u32::decode(reader)?,
            max_block_txs: u32::decode(reader)?,
            max_payload_bytes: u32::decode(reader)?,
            max_sync_blocks: u32::decode(reader)?,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitsError {
    Zero {
        field: &'static str,
    },
    AboveMaximum {
        field: &'static str,
        value: u32,
        max: u32,
    },
    TxLargerThanPayload,
}

impl fmt::Display for LimitsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Zero { field } => write!(f, "{field} must be positive"),
            Self::AboveMaximum { field, value, max } => {
                write!(f, "{field} = {value} exceeds protocol maximum {max}")
            }
            Self::TxLargerThanPayload => write!(f, "max_tx_bytes exceeds max_payload_bytes"),
        }
    }
}

impl std::error::Error for LimitsError {}

/// View timing in milliseconds (decisions D-14 and D-22).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Timing {
    /// Assumed message delay bound `Δ`.
    pub delta_ms: u64,
    /// First view timer `d_0`.
    pub base_ms: u64,
    /// Upper bound on the view timer.
    pub cap_ms: u64,
}

impl Timing {
    pub const DEFAULT: Self = Self {
        delta_ms: 250,
        base_ms: 1000,
        cap_ms: 30_000,
    };

    pub fn validate(&self) -> Result<(), TimingError> {
        if self.delta_ms == 0 {
            return Err(TimingError::ZeroDelta);
        }
        match self.delta_ms.checked_mul(4) {
            Some(min_base) if self.base_ms >= min_base => {}
            _ => {
                return Err(TimingError::BaseBelowFourDelta {
                    base_ms: self.base_ms,
                    delta_ms: self.delta_ms,
                });
            }
        }
        if self.cap_ms < self.base_ms {
            return Err(TimingError::CapBelowBase {
                cap_ms: self.cap_ms,
                base_ms: self.base_ms,
            });
        }
        Ok(())
    }
}

impl Default for Timing {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl Encode for Timing {
    fn encode(&self, out: &mut Vec<u8>) {
        self.delta_ms.encode(out);
        self.base_ms.encode(out);
        self.cap_ms.encode(out);
    }
}

impl Decode for Timing {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            delta_ms: u64::decode(reader)?,
            base_ms: u64::decode(reader)?,
            cap_ms: u64::decode(reader)?,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimingError {
    ZeroDelta,
    BaseBelowFourDelta { base_ms: u64, delta_ms: u64 },
    CapBelowBase { cap_ms: u64, base_ms: u64 },
}

impl fmt::Display for TimingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroDelta => write!(f, "delta must be positive"),
            Self::BaseBelowFourDelta { base_ms, delta_ms } => {
                write!(f, "base {base_ms} ms is below 4 x delta ({delta_ms} ms)")
            }
            Self::CapBelowBase { cap_ms, base_ms } => {
                write!(f, "cap {cap_ms} ms is below base {base_ms} ms")
            }
        }
    }
}

impl std::error::Error for TimingError {}

/// What a decoder needs from genesis (D-154): the protocol version, which
/// selects the encoding (version 2 adds block timestamps); the resource
/// limits; and from version 2 the epoch length, which says where a state claim
/// carries the next set's hash (D-152).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Wire {
    pub protocol_version: u16,
    pub limits: ProtocolLimits,
    pub epoch_length: Option<u64>,
}

impl Wire {
    /// Protocol version 0 with the D-31 limits; tests and tools.
    pub const DEFAULT: Self = Self::new(0, ProtocolLimits::DEFAULT);

    /// A chain before version 2, which has no epoch length.
    pub const fn new(protocol_version: u16, limits: ProtocolLimits) -> Self {
        Self {
            protocol_version,
            limits,
            epoch_length: None,
        }
    }

    /// A chain from version 2, with its genesis epoch length.
    pub const fn with_epochs(
        protocol_version: u16,
        limits: ProtocolLimits,
        epoch_length: u64,
    ) -> Self {
        Self {
            protocol_version,
            limits,
            epoch_length: Some(epoch_length),
        }
    }

    /// Whether `height` ends an epoch (D-150): a positive multiple of the
    /// epoch length, from version 2.
    pub fn is_boundary(&self, height: Height) -> bool {
        self.is_v2()
            && self.epoch_length.is_some_and(|length| {
                length > 0 && height.get() > 0 && height.get().is_multiple_of(length)
            })
    }

    pub const fn limits(&self) -> &ProtocolLimits {
        &self.limits
    }

    /// Version 2 and later: headers carry the proposer's timestamp and payload
    /// entries carry a kind byte.
    pub const fn is_v2(&self) -> bool {
        self.protocol_version >= crate::context::PROTOCOL_V2
    }

    /// Version 3 and later: certified checkpoints also carry the commitment
    /// 2 certificate (D-203).
    pub const fn is_v3(&self) -> bool {
        self.protocol_version >= crate::context::PROTOCOL_V3
    }

    /// Version 4 and later: wallet entries travel in their own gossip
    /// message (D-214).
    pub const fn is_v4(&self) -> bool {
        self.protocol_version >= crate::context::PROTOCOL_V4
    }

    /// Version 5 and later: evidence and registrations (D-220).
    pub const fn is_v5(&self) -> bool {
        self.protocol_version >= crate::context::PROTOCOL_V5
    }

    pub fn decode_limits(&self) -> DecodeLimits {
        self.limits.decode_limits()
    }
}

/// Decoding that needs the genesis version and limits, for values whose
/// encoding depends on the version or that have unbounded parts (blocks,
/// payloads, and anything containing them).
pub trait DecodeWith: Sized {
    fn decode_with(reader: &mut Reader<'_>, wire: &Wire) -> Result<Self, DecodeError>;
}

/// Decodes one value under `wire` and rejects trailing bytes.
pub fn decode_exact_with<T: DecodeWith>(bytes: &[u8], wire: &Wire) -> Result<T, DecodeError> {
    let mut reader = Reader::new(bytes, wire.decode_limits());
    let value = T::decode_with(&mut reader, wire)?;
    reader.finish()?;
    Ok(value)
}

/// Reads a sequence length and checks it against `max` and the codec limit,
/// then against the remaining input.
pub(crate) fn bounded_len(reader: &mut Reader<'_>, max: u32) -> Result<usize, DecodeError> {
    let len = u32::decode(reader)?;
    let max = max.min(reader.limits().max_seq_len);
    if len > max {
        return Err(DecodeError::LengthLimit { len, max });
    }
    let len =
        usize::try_from(len).map_err(|_| DecodeError::Invalid("length exceeds address space"))?;
    if len > reader.remaining() {
        return Err(DecodeError::UnexpectedEnd {
            needed: len,
            remaining: reader.remaining(),
        });
    }
    Ok(len)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid() {
        assert_eq!(ProtocolLimits::DEFAULT.validate(), Ok(()));
        assert_eq!(ProtocolLimits::MAXIMA.validate(), Ok(()));
        assert_eq!(Timing::DEFAULT.validate(), Ok(()));
        // D-76: the default cap is 16 MiB; at the protocol maxima it grows to
        // hold two maximal blocks.
        assert_eq!(
            ProtocolLimits::DEFAULT.max_sync_response_bytes(),
            16 * 1024 * 1024
        );
        let max = ProtocolLimits::MAXIMA;
        assert!(max.max_sync_response_bytes() >= 2 * max.max_block_bytes());
    }

    #[test]
    fn limits_reject_zero_excess_and_inconsistency() {
        let mut zero = ProtocolLimits::DEFAULT;
        zero.max_block_txs = 0;
        assert_eq!(
            zero.validate(),
            Err(LimitsError::Zero {
                field: "max_block_txs"
            })
        );

        let mut excess = ProtocolLimits::DEFAULT;
        excess.max_sync_blocks = 1025;
        assert_eq!(
            excess.validate(),
            Err(LimitsError::AboveMaximum {
                field: "max_sync_blocks",
                value: 1025,
                max: 1024
            })
        );

        let mut inverted = ProtocolLimits::DEFAULT;
        inverted.max_payload_bytes = inverted.max_tx_bytes - 1;
        assert_eq!(inverted.validate(), Err(LimitsError::TxLargerThanPayload));
    }

    #[test]
    fn timing_boundaries() {
        let t = |delta_ms, base_ms, cap_ms| {
            Timing {
                delta_ms,
                base_ms,
                cap_ms,
            }
            .validate()
        };
        assert_eq!(t(0, 1000, 1000), Err(TimingError::ZeroDelta));
        assert_eq!(t(250, 1000, 1000), Ok(()));
        assert_eq!(
            t(250, 999, 30_000),
            Err(TimingError::BaseBelowFourDelta {
                base_ms: 999,
                delta_ms: 250
            })
        );
        assert_eq!(
            t(250, 1000, 999),
            Err(TimingError::CapBelowBase {
                cap_ms: 999,
                base_ms: 1000
            })
        );
        assert_eq!(
            t(u64::MAX, u64::MAX, u64::MAX),
            Err(TimingError::BaseBelowFourDelta {
                base_ms: u64::MAX,
                delta_ms: u64::MAX
            })
        );
    }
}
