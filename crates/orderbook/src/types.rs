//! Identifiers, sides, order types and bounds (D-111, D-113, D-118).

use sagittarius_types::{Decode, DecodeError, Encode, Reader};

macro_rules! id_u32 {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub u32);

        impl Encode for $name {
            fn encode(&self, out: &mut Vec<u8>) {
                self.0.encode(out);
            }
        }

        impl Decode for $name {
            fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
                u32::decode(reader).map(Self)
            }
        }
    };
}

id_u32!(
    /// An asset listed in the application genesis.
    AssetId
);
id_u32!(
    /// A market listed in the application genesis.
    MarketId
);

/// The position of the action that placed an order: `height ‖ tx_index ‖
/// action_index`. The derived order is time priority: lower is older (D-113).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OrderId {
    pub height: u64,
    pub tx_index: u32,
    pub action_index: u16,
}

impl OrderId {
    pub const fn new(height: u64, tx_index: u32, action_index: u16) -> Self {
        Self {
            height,
            tx_index,
            action_index,
        }
    }
}

impl Encode for OrderId {
    fn encode(&self, out: &mut Vec<u8>) {
        self.height.encode(out);
        self.tx_index.encode(out);
        self.action_index.encode(out);
    }
}

impl Decode for OrderId {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            height: u64::decode(reader)?,
            tx_index: u32::decode(reader)?,
            action_index: u16::decode(reader)?,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Side {
    Bid,
    Ask,
}

impl Side {
    #[must_use]
    pub const fn opposite(self) -> Self {
        match self {
            Self::Bid => Self::Ask,
            Self::Ask => Self::Bid,
        }
    }

    pub(crate) const fn index(self) -> usize {
        match self {
            Self::Bid => 0,
            Self::Ask => 1,
        }
    }

    /// Whether a resting order at `resting` crosses an incoming order on
    /// this side at `limit`.
    pub const fn crosses(self, limit: u64, resting: u64) -> bool {
        match self {
            Self::Bid => resting <= limit,
            Self::Ask => resting >= limit,
        }
    }
}

impl Encode for Side {
    fn encode(&self, out: &mut Vec<u8>) {
        out.push(match self {
            Self::Bid => 0,
            Self::Ask => 1,
        });
    }
}

impl Decode for Side {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        match u8::decode(reader)? {
            0 => Ok(Self::Bid),
            1 => Ok(Self::Ask),
            tag => Err(DecodeError::InvalidTag {
                type_name: "Side",
                tag,
            }),
        }
    }
}

/// Time in force (D-113).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Tif {
    /// Good-till-cancel: the remainder rests.
    Gtc,
    /// Immediate-or-cancel: the remainder is cancelled.
    Ioc,
    /// Rejected if it would cross; otherwise rests whole.
    PostOnly,
}

impl Encode for Tif {
    fn encode(&self, out: &mut Vec<u8>) {
        out.push(match self {
            Self::Gtc => 0,
            Self::Ioc => 1,
            Self::PostOnly => 2,
        });
    }
}

impl Decode for Tif {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        match u8::decode(reader)? {
            0 => Ok(Self::Gtc),
            1 => Ok(Self::Ioc),
            2 => Ok(Self::PostOnly),
            tag => Err(DecodeError::InvalidTag {
                type_name: "Tif",
                tag,
            }),
        }
    }
}

/// Bounds on the book (D-118).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Resting orders one account may hold across all markets.
    pub max_open_per_account: u32,
    /// Resting orders on one side of one market.
    pub max_orders_per_side: u32,
    /// Resting orders one incoming order may touch (fills and self-trade
    /// cancels); past that its remainder is cancelled.
    pub match_limit: u32,
}

impl Limits {
    /// 1,000 per account, 100,000 per side, 1,000 touched per order.
    pub const D118: Self = Self {
        max_open_per_account: 1_000,
        max_orders_per_side: 100_000,
        match_limit: 1_000,
    };
}
