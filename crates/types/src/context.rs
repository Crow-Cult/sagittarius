//! Protocol context bound into every signature and block ID.

use crate::codec::{Decode, DecodeError, Encode, Reader};
use crate::primitives::ChainId;

/// The base protocol version (the key-value application only).
pub const PROTOCOL_VERSION: u16 = 0;

/// Version 2 (M6, D-154): block headers carry the proposer's timestamp
/// (D-138) and payload entries carry a kind byte (D-149).
pub const PROTOCOL_V2: u16 = 2;

/// Version 3 (M8, D-203): validators also certify commitment version 2, the
/// state tree's root (D-202), at every certified height; the exchange only.
pub const PROTOCOL_V3: u16 = 3;

/// Version 3 with wallet accounts and agent keys on the exchange (W4,
/// D-209, D-212): payload entries of kinds `0x02` and `0x03`.
pub const PROTOCOL_V4: u16 = 4;

/// Version 4 with accountability (M9, D-217 to D-220): payload entries of
/// kinds `0x04` (evidence) and `0x05` (registration), bonds and slashing.
pub const PROTOCOL_V5: u16 = 5;

/// `chain_id ‖ protocol_version`, prefixed to every signed statement and to
/// every block-ID preimage, so nothing signed on one chain or version is valid
/// on another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ProtocolContext {
    chain_id: ChainId,
    protocol_version: u16,
}

impl ProtocolContext {
    pub const fn new(chain_id: ChainId, protocol_version: u16) -> Self {
        Self {
            chain_id,
            protocol_version,
        }
    }

    pub const fn chain_id(&self) -> ChainId {
        self.chain_id
    }

    pub const fn protocol_version(&self) -> u16 {
        self.protocol_version
    }

    /// Version 2 and later: block timestamps and payload entry kinds.
    pub const fn is_v2(&self) -> bool {
        self.protocol_version >= PROTOCOL_V2
    }

    /// Version 3 and later: commitment 2 is certified beside commitment 1.
    pub const fn is_v3(&self) -> bool {
        self.protocol_version >= PROTOCOL_V3
    }

    /// Version 4 and later: wallet actions and agent transactions (D-212).
    pub const fn is_v4(&self) -> bool {
        self.protocol_version >= PROTOCOL_V4
    }

    /// Version 5 and later: evidence, registrations and bonds (D-220).
    pub const fn is_v5(&self) -> bool {
        self.protocol_version >= PROTOCOL_V5
    }
}

impl Encode for ProtocolContext {
    fn encode(&self, out: &mut Vec<u8>) {
        self.chain_id.encode(out);
        self.protocol_version.encode(out);
    }
}

impl Decode for ProtocolContext {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            chain_id: ChainId::decode(reader)?,
            protocol_version: u16::decode(reader)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::{DecodeLimits, decode_exact};
    use crate::primitives::Digest;

    #[test]
    fn encodes_as_chain_id_then_version() {
        let context = ProtocolContext::new(ChainId::new(Digest::new([0xab; 32])), 0x0102);
        let bytes = context.to_canonical_bytes();
        assert_eq!(bytes.len(), 34);
        assert_eq!(&bytes[..32], &[0xab; 32]);
        assert_eq!(&bytes[32..], &[0x01, 0x02]);
        assert_eq!(
            decode_exact::<ProtocolContext>(&bytes, DecodeLimits::new(0, 0)),
            Ok(context)
        );
    }
}
