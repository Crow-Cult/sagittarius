//! One result per applied action.
//!
//! ```text
//! ActionResult = 0x00 Done
//!              | 0x01 Placed ‖ order_id ‖ filled u64 ‖ rested u64 ‖ Vec<Fill> ‖ end u8
//!              | 0x02 Rejected ‖ reason u8
//! Fill = maker OrderId ‖ maker [32] ‖ price u64 ‖ size u64 ‖ taker_fee u64 ‖ maker_fee u64
//! ```
//!
//! A self-trade cancel (D-114) is a fill of size 0 with no fees.

use sagittarius_types::{
    AccountId, Decode, DecodeError, DecodeLimits, Encode, Reader, decode_exact,
};

use crate::types::OrderId;

/// Why an action changed nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Reason {
    UnknownMarket,
    UnknownAsset,
    /// Price 0, or size below the market minimum.
    TooSmall,
    /// An amount does not fit `u64`, or a mint would exceed the supply cap.
    Overflow,
    TooManyOrders,
    BookFull,
    WouldTake,
    InsufficientBalance,
    UnknownOrder,
    NotOwner,
    Unauthorized,
    ZeroAmount,
    /// Bond or Unbond for a validator the sender does not operate (D-220).
    NotOperator,
    /// Unbond of more than is bonded.
    InsufficientBond,
    /// Bond to a caught key (D-219).
    KeyRemoved,
}

const REASONS: [Reason; 15] = [
    Reason::UnknownMarket,
    Reason::UnknownAsset,
    Reason::TooSmall,
    Reason::Overflow,
    Reason::TooManyOrders,
    Reason::BookFull,
    Reason::WouldTake,
    Reason::InsufficientBalance,
    Reason::UnknownOrder,
    Reason::NotOwner,
    Reason::Unauthorized,
    Reason::ZeroAmount,
    Reason::NotOperator,
    Reason::InsufficientBond,
    Reason::KeyRemoved,
];

impl Reason {
    /// The encoded tag: the position in the list above, from 0.
    pub fn code(self) -> u8 {
        match self {
            Self::UnknownMarket => 0,
            Self::UnknownAsset => 1,
            Self::TooSmall => 2,
            Self::Overflow => 3,
            Self::TooManyOrders => 4,
            Self::BookFull => 5,
            Self::WouldTake => 6,
            Self::InsufficientBalance => 7,
            Self::UnknownOrder => 8,
            Self::NotOwner => 9,
            Self::Unauthorized => 10,
            Self::ZeroAmount => 11,
            Self::NotOperator => 12,
            Self::InsufficientBond => 13,
            Self::KeyRemoved => 14,
        }
    }
}

/// How a placed order finished matching.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum End {
    /// Filled, or the remainder rests.
    Done,
    /// An IOC remainder was cancelled.
    IocCancelled,
    /// The match limit was reached and the remainder cancelled (D-118).
    MatchLimit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fill {
    pub maker_order: OrderId,
    pub maker: AccountId,
    /// The resting order's price, in ticks.
    pub price: u64,
    /// Lots; 0 for a self-trade cancel.
    pub size: u64,
    pub taker_fee: u64,
    pub maker_fee: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActionResult {
    Done,
    Placed {
        order: OrderId,
        filled: u64,
        rested: u64,
        fills: Vec<Fill>,
        end: End,
    },
    Rejected(Reason),
}

impl ActionResult {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, DecodeError> {
        decode_exact(bytes, DecodeLimits::new(0, u32::MAX))
    }
}

impl Encode for Fill {
    fn encode(&self, out: &mut Vec<u8>) {
        self.maker_order.encode(out);
        self.maker.encode(out);
        self.price.encode(out);
        self.size.encode(out);
        self.taker_fee.encode(out);
        self.maker_fee.encode(out);
    }
}

impl Decode for Fill {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            maker_order: OrderId::decode(reader)?,
            maker: AccountId::decode(reader)?,
            price: u64::decode(reader)?,
            size: u64::decode(reader)?,
            taker_fee: u64::decode(reader)?,
            maker_fee: u64::decode(reader)?,
        })
    }
}

impl Encode for ActionResult {
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Self::Done => out.push(0),
            Self::Placed {
                order,
                filled,
                rested,
                fills,
                end,
            } => {
                out.push(1);
                order.encode(out);
                filled.encode(out);
                rested.encode(out);
                fills.encode(out);
                out.push(match end {
                    End::Done => 0,
                    End::IocCancelled => 1,
                    End::MatchLimit => 2,
                });
            }
            Self::Rejected(reason) => {
                out.push(2);
                out.push(reason.code());
            }
        }
    }
}

impl Decode for ActionResult {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        match u8::decode(reader)? {
            0 => Ok(Self::Done),
            1 => Ok(Self::Placed {
                order: OrderId::decode(reader)?,
                filled: u64::decode(reader)?,
                rested: u64::decode(reader)?,
                fills: Vec::decode(reader)?,
                end: match u8::decode(reader)? {
                    0 => End::Done,
                    1 => End::IocCancelled,
                    2 => End::MatchLimit,
                    tag => {
                        return Err(DecodeError::InvalidTag {
                            type_name: "End",
                            tag,
                        });
                    }
                },
            }),
            2 => {
                let tag = u8::decode(reader)?;
                REASONS
                    .get(usize::from(tag))
                    .copied()
                    .map(Self::Rejected)
                    .ok_or(DecodeError::InvalidTag {
                        type_name: "Reason",
                        tag,
                    })
            }
            tag => Err(DecodeError::InvalidTag {
                type_name: "ActionResult",
                tag,
            }),
        }
    }
}
