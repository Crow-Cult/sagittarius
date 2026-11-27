//! Transaction bodies: a canonical list of at most 16 actions.
//!
//! ```text
//! Body   = u32 count ‖ Action × count
//! Action = 0x00 Place    ‖ market u32 ‖ side u8 ‖ price u64 ‖ size u64 ‖ tif u8
//!        | 0x01 Cancel   ‖ market u32 ‖ order_id OrderId
//!        | 0x02 Transfer ‖ asset u32 ‖ to [32] ‖ amount u64
//!        | 0x03 Mint     ‖ asset u32 ‖ to [32] ‖ amount u64
//!        | 0x04 Bond     ‖ validator [32] ‖ amount u64      (version 5, D-220)
//!        | 0x05 Unbond   ‖ validator [32] ‖ amount u64      (version 5)
//! ```
//!
//! Bond and Unbond decode here on any version; execution refuses a body
//! holding one before version 5 as `Malformed`, as if it did not decode.

use sagittarius_types::{
    AccountId, Decode, DecodeError, DecodeLimits, Encode, Reader, ValidatorId, decode_exact,
};

use crate::types::{AssetId, MarketId, OrderId, Side, Tif};

/// Actions in one body.
pub const MAX_ACTIONS: u32 = 16;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Place {
        market: MarketId,
        side: Side,
        /// Ticks.
        price: u64,
        /// Lots.
        size: u64,
        tif: Tif,
    },
    Cancel {
        market: MarketId,
        order: OrderId,
    },
    Transfer {
        asset: AssetId,
        to: AccountId,
        amount: u64,
    },
    Mint {
        asset: AssetId,
        to: AccountId,
        amount: u64,
    },
    /// From the sender's available bond asset to `validator`'s bond
    /// (version 5, D-220).
    Bond {
        validator: ValidatorId,
        amount: u64,
    },
    /// From `validator`'s bond to its unbonding funds (version 5).
    Unbond {
        validator: ValidatorId,
        amount: u64,
    },
}

/// The D-112 phase an action runs in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Phase {
    /// Mints, transfers and cancels.
    Funds,
    /// Post-only orders.
    Makers,
    /// GTC and IOC orders.
    Takers,
}

impl Action {
    pub fn phase(&self) -> Phase {
        match self {
            Self::Place {
                tif: Tif::PostOnly, ..
            } => Phase::Makers,
            Self::Place { .. } => Phase::Takers,
            Self::Cancel { .. }
            | Self::Transfer { .. }
            | Self::Mint { .. }
            | Self::Bond { .. }
            | Self::Unbond { .. } => Phase::Funds,
        }
    }

    /// Bond or Unbond: version 5 only (D-220).
    pub fn is_stake(&self) -> bool {
        matches!(self, Self::Bond { .. } | Self::Unbond { .. })
    }
}

impl Encode for Action {
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Self::Place {
                market,
                side,
                price,
                size,
                tif,
            } => {
                out.push(0);
                market.encode(out);
                side.encode(out);
                price.encode(out);
                size.encode(out);
                tif.encode(out);
            }
            Self::Cancel { market, order } => {
                out.push(1);
                market.encode(out);
                order.encode(out);
            }
            Self::Transfer { asset, to, amount } => {
                out.push(2);
                asset.encode(out);
                to.encode(out);
                amount.encode(out);
            }
            Self::Mint { asset, to, amount } => {
                out.push(3);
                asset.encode(out);
                to.encode(out);
                amount.encode(out);
            }
            Self::Bond { validator, amount } => {
                out.push(4);
                validator.encode(out);
                amount.encode(out);
            }
            Self::Unbond { validator, amount } => {
                out.push(5);
                validator.encode(out);
                amount.encode(out);
            }
        }
    }
}

impl Decode for Action {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        match u8::decode(reader)? {
            0 => Ok(Self::Place {
                market: MarketId::decode(reader)?,
                side: Side::decode(reader)?,
                price: u64::decode(reader)?,
                size: u64::decode(reader)?,
                tif: Tif::decode(reader)?,
            }),
            1 => Ok(Self::Cancel {
                market: MarketId::decode(reader)?,
                order: OrderId::decode(reader)?,
            }),
            2 => Ok(Self::Transfer {
                asset: AssetId::decode(reader)?,
                to: AccountId::decode(reader)?,
                amount: u64::decode(reader)?,
            }),
            3 => Ok(Self::Mint {
                asset: AssetId::decode(reader)?,
                to: AccountId::decode(reader)?,
                amount: u64::decode(reader)?,
            }),
            4 => Ok(Self::Bond {
                validator: ValidatorId::decode(reader)?,
                amount: u64::decode(reader)?,
            }),
            5 => Ok(Self::Unbond {
                validator: ValidatorId::decode(reader)?,
                amount: u64::decode(reader)?,
            }),
            tag => Err(DecodeError::InvalidTag {
                type_name: "Action",
                tag,
            }),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Body {
    pub actions: Vec<Action>,
}

impl Body {
    pub fn new(actions: Vec<Action>) -> Self {
        Self { actions }
    }

    /// Exactly one encoding is accepted; more than [`MAX_ACTIONS`] actions,
    /// an unknown tag or a trailing byte is an error (`Malformed`, D-61).
    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        decode_exact(bytes, DecodeLimits::new(0, MAX_ACTIONS))
    }
}

impl Encode for Body {
    fn encode(&self, out: &mut Vec<u8>) {
        self.actions.encode(out);
    }
}

impl Decode for Body {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        Vec::decode(reader).map(|actions| Self { actions })
    }
}
