//! Shared fixtures: two markets over three assets.
#![allow(dead_code, unreachable_pub)]

use sagittarius_crypto::Blake3Hasher;
use sagittarius_orderbook::{
    Action, Admitted, Asset, AssetId, Config, Exchange, Limits, Market, MarketId, OrderId, Side,
    Tif,
};
use sagittarius_types::{AccountId, Digest};

pub const BTC: AssetId = AssetId(0);
pub const USDC: AssetId = AssetId(1);
pub const ETH: AssetId = AssetId(2);
pub const BTC_USDC: MarketId = MarketId(0);
pub const ETH_USDC: MarketId = MarketId(1);

pub fn account(n: u8) -> AccountId {
    AccountId::new(Digest::new([n; 32]))
}

pub const FEES: u8 = 9;
pub const FAUCET: u8 = 8;

pub fn assets() -> Vec<Asset> {
    vec![
        Asset {
            id: BTC,
            symbol: b"BTC".to_vec(),
            decimals: 8,
        },
        Asset {
            id: USDC,
            symbol: b"USDC".to_vec(),
            decimals: 6,
        },
        Asset {
            id: ETH,
            symbol: b"ETH".to_vec(),
            decimals: 18,
        },
    ]
}

/// BTC/USDC: 0.0001 BTC lots, 0.01 USDC price step, maker 10 bps, taker 20.
/// ETH/USDC: 3 units per lot, tick value 7, minimum 2 lots, maker 0, taker 35.
pub fn markets() -> Vec<Market> {
    vec![
        Market {
            id: BTC_USDC,
            base: BTC,
            quote: USDC,
            lot_size: 10_000,
            tick_value: 1,
            min_lots: 1,
            maker_fee_bps: 10,
            taker_fee_bps: 20,
        },
        Market {
            id: ETH_USDC,
            base: ETH,
            quote: USDC,
            lot_size: 3,
            tick_value: 7,
            min_lots: 2,
            maker_fee_bps: 0,
            taker_fee_bps: 35,
        },
    ]
}

pub fn config(limits: Limits) -> Config {
    Config::new(
        assets(),
        markets(),
        account(FEES),
        Some(account(FAUCET)),
        limits,
    )
    .expect("fixture config is valid")
}

/// Accounts 1 to 4 with `amount` of every asset.
pub fn funded(limits: Limits, amount: u64) -> Exchange {
    let mut balances = Vec::new();
    for n in 1..=4 {
        for asset in [BTC, USDC, ETH] {
            balances.push((account(n), asset, amount));
        }
    }
    Exchange::genesis(config(limits), &Blake3Hasher, &balances).expect("fixture genesis")
}

pub fn tx(index: u32, sender: u8, actions: Vec<Action>) -> Admitted {
    Admitted {
        tx_index: index,
        sender: account(sender),
        actions,
    }
}

pub fn place(market: MarketId, side: Side, price: u64, lots: u64, tif: Tif) -> Action {
    Action::Place {
        market,
        side,
        price,
        size: lots,
        tif,
    }
}

pub fn gtc(side: Side, price: u64, lots: u64) -> Action {
    place(BTC_USDC, side, price, lots, Tif::Gtc)
}

pub fn id(height: u64, tx_index: u32, action_index: u16) -> OrderId {
    OrderId::new(height, tx_index, action_index)
}
