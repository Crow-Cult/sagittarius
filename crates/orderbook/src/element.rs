//! State elements: one per item, hashed into the `LtHash16` accumulator
//! (D-99). A snapshot entry is its element without the tag byte.
//!
//! ```text
//! 0x01 ‖ account [32] ‖ nonce u64                                  (nonce > 0)
//! 0x02 ‖ account [32] ‖ asset u32 ‖ available u64 ‖ locked u64     (non-zero balance)
//! 0x03 ‖ asset u32 ‖ supply u64                                    (supply > 0)
//! 0x04 ‖ market u32 ‖ OrderId ‖ owner [32] ‖ side u8 ‖ price u64 ‖ remaining u64
//! ```

use sagittarius_types::{AccountId, Encode};

use crate::types::{AssetId, MarketId, OrderId, Side};

pub const NONCE: u8 = 0x01;
pub const BALANCE: u8 = 0x02;
pub const SUPPLY: u8 = 0x03;
pub const ORDER: u8 = 0x04;

/// The identity prefix of an element, its key in the commitment version 2
/// tree (D-202): the tag and what names the item, not what it holds.
///
/// ```text
/// nonce:   0x01 ‖ account                 (33 bytes)
/// balance: 0x02 ‖ account ‖ asset         (37 bytes)
/// supply:  0x03 ‖ asset                   (5 bytes)
/// order:   0x04 ‖ market ‖ OrderId        (19 bytes)
/// ```
///
/// `None` if `element` is not one: an unknown tag, or nothing after the key.
pub fn key(element: &[u8]) -> Option<&[u8]> {
    let len = match *element.first()? {
        NONCE => 1 + 32,
        BALANCE => 1 + 32 + 4,
        SUPPLY => 1 + 4,
        ORDER => 1 + 4 + 14,
        _ => return None,
    };
    (element.len() > len).then(|| &element[..len])
}

pub fn nonce(account: &AccountId, nonce: u64) -> Vec<u8> {
    let mut out = vec![NONCE];
    account.encode(&mut out);
    nonce.encode(&mut out);
    out
}

pub fn balance(account: &AccountId, asset: AssetId, available: u64, locked: u64) -> Vec<u8> {
    let mut out = vec![BALANCE];
    account.encode(&mut out);
    asset.encode(&mut out);
    available.encode(&mut out);
    locked.encode(&mut out);
    out
}

pub fn supply(asset: AssetId, supply: u64) -> Vec<u8> {
    let mut out = vec![SUPPLY];
    asset.encode(&mut out);
    supply.encode(&mut out);
    out
}

pub fn order(
    market: MarketId,
    id: OrderId,
    owner: &AccountId,
    side: Side,
    price: u64,
    remaining: u64,
) -> Vec<u8> {
    let mut out = vec![ORDER];
    market.encode(&mut out);
    id.encode(&mut out);
    owner.encode(&mut out);
    side.encode(&mut out);
    price.encode(&mut out);
    remaining.encode(&mut out);
    out
}
