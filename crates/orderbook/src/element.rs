//! State elements: one per item, hashed into the `LtHash16` accumulator
//! (D-99). A snapshot entry is its element without the tag byte.
//!
//! ```text
//! 0x01 ‖ account [32] ‖ nonce u64                                  (nonce > 0)
//! 0x02 ‖ account [32] ‖ asset u32 ‖ available u64 ‖ locked u64     (non-zero balance)
//! 0x03 ‖ asset u32 ‖ supply u64                                    (supply > 0)
//! 0x04 ‖ market u32 ‖ OrderId ‖ owner [32] ‖ side u8 ‖ price u64 ‖ remaining u64
//! 0x05 ‖ account [32] ‖ agent [32] ‖ approval u64 ‖ expires_at u64 ‖ nonce u64 ‖ name Bytes
//!                                                                  (an agent, version 4)
//! 0x06 ‖ validator [32] ‖ operator [32]                            (version 5, D-220)
//! 0x07 ‖ validator [32] ‖ bonded u64
//! 0x08 ‖ validator [32] ‖ requested_at u64 ‖ amount u64
//! 0x09 ‖ validator [32] ‖ epoch u64 ‖ power u64 ‖ total u64 ‖ offence_time u64
//!      ‖ base u64 ‖ rate_ppb u32 ‖ slashed u64
//! 0x0A ‖ validator [32] ‖ served_until u64
//! 0x0B ‖ asset u32 ‖ burnt u64
//! 0x0C ‖ epoch u64 ‖ set_hash [32] ‖ total_power u64 ‖ ended_at u64
//! ```

use sagittarius_types::{AccountId, Encode, PublicKeyBytes, encode_bytes};

use crate::types::{AssetId, MarketId, OrderId, Side};

pub const NONCE: u8 = 0x01;
pub const BALANCE: u8 = 0x02;
pub const SUPPLY: u8 = 0x03;
pub const ORDER: u8 = 0x04;
pub const AGENT: u8 = 0x05;
pub const REGISTRATION: u8 = 0x06;
pub const BOND: u8 = 0x07;
pub const UNBONDING: u8 = 0x08;
pub const CAUGHT: u8 = 0x09;
pub const SERVED: u8 = 0x0A;
pub const BURNT: u8 = 0x0B;
pub const EPOCH: u8 = 0x0C;

/// The identity prefix of an element, its key in the commitment version 2
/// tree (D-202): the tag and what names the item, not what it holds.
///
/// ```text
/// nonce:   0x01 ‖ account                 (33 bytes)
/// balance: 0x02 ‖ account ‖ asset         (37 bytes)
/// supply:  0x03 ‖ asset                   (5 bytes)
/// order:   0x04 ‖ market ‖ OrderId        (19 bytes)
/// agent:   0x05 ‖ account ‖ agent         (65 bytes)
/// ```
///
/// `None` if `element` is not one: an unknown tag, or nothing after the key.
pub fn key(element: &[u8]) -> Option<&[u8]> {
    let len = match *element.first()? {
        NONCE | REGISTRATION | BOND | CAUGHT | SERVED => 1 + 32,
        BALANCE => 1 + 32 + 4,
        SUPPLY | BURNT => 1 + 4,
        ORDER => 1 + 4 + 14,
        AGENT => 1 + 32 + 32,
        UNBONDING => 1 + 32 + 8,
        EPOCH => 1 + 8,
        _ => return None,
    };
    (element.len() > len).then(|| &element[..len])
}

/// The key of an account's nonce element, whether or not it exists.
pub fn nonce_key(account: &AccountId) -> Vec<u8> {
    let mut out = vec![NONCE];
    account.encode(&mut out);
    out
}

/// The key of an account's balance of `asset`, whether or not it exists.
pub fn balance_key(account: &AccountId, asset: AssetId) -> Vec<u8> {
    let mut out = vec![BALANCE];
    account.encode(&mut out);
    asset.encode(&mut out);
    out
}

/// The key of order `id` in `market`, whether or not it rests.
pub fn order_key(market: MarketId, id: OrderId) -> Vec<u8> {
    let mut out = vec![ORDER];
    market.encode(&mut out);
    id.encode(&mut out);
    out
}

/// The key of `agent`'s record for `account`, whether or not it exists.
pub fn agent_key(account: &AccountId, agent: &PublicKeyBytes) -> Vec<u8> {
    let mut out = vec![AGENT];
    account.encode(&mut out);
    agent.encode(&mut out);
    out
}

pub fn agent(
    account: &AccountId,
    agent: &PublicKeyBytes,
    approval: u64,
    expires_at: u64,
    nonce: u64,
    name: &[u8],
) -> Vec<u8> {
    let mut out = agent_key(account, agent);
    approval.encode(&mut out);
    expires_at.encode(&mut out);
    nonce.encode(&mut out);
    encode_bytes(name, &mut out);
    out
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

/// Version 5 (D-220): the elements of stake, evidence and slashing, each
/// `tag ‖ fields`.
pub fn stake(tag: u8, fields: &[&dyn Encode]) -> Vec<u8> {
    let mut out = vec![tag];
    for f in fields {
        f.encode(&mut out);
    }
    out
}

/// The key of a validator's element of kind `tag` (registration, bond,
/// caught, served), whether or not it exists.
pub fn validator_key(tag: u8, validator: &sagittarius_types::ValidatorId) -> Vec<u8> {
    let mut out = vec![tag];
    validator.encode(&mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use sagittarius_types::Digest;

    /// The key builders give exactly the prefix [`key`] takes from an
    /// element (D-202).
    #[test]
    fn keys_are_the_elements_identity_prefixes() {
        let a = AccountId::new(Digest::new([7; 32]));
        let id = OrderId::new(5, 6, 7);
        assert_eq!(key(&nonce(&a, 3)), Some(nonce_key(&a).as_slice()));
        assert_eq!(
            key(&balance(&a, AssetId(2), 4, 5)),
            Some(balance_key(&a, AssetId(2)).as_slice())
        );
        assert_eq!(
            key(&order(MarketId(1), id, &a, Side::Ask, 9, 8)),
            Some(order_key(MarketId(1), id).as_slice())
        );
        assert_eq!(key(&supply(AssetId(1), 9)).map(<[u8]>::len), Some(5));
        let k = PublicKeyBytes::new([9; 32]);
        assert_eq!(
            key(&agent(&a, &k, 1, 2, 3, b"Laptop")),
            Some(agent_key(&a, &k).as_slice())
        );
        assert_eq!(key(&[0x05, 0]), None);
        assert_eq!(key(&[0x06, 0]), None);
        assert_eq!(key(&nonce_key(&a)), None, "a key alone is not an element");
    }
}
