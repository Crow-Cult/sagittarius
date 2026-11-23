//! D-122: at least 100,000 actions per second on one core, release build.
//!
//!     cargo test -p sagittarius-orderbook --release --test throughput -- --ignored --nocapture
//!
//! Ignored by default: a debug build or a busy CI runner says nothing about
//! the target.

// A speed measurement times itself; the engine it measures still never
// reads a clock (D-185).
#![allow(clippy::disallowed_types, clippy::disallowed_methods)]

use std::collections::BTreeMap;
use std::time::Instant;

use sagittarius_crypto::Blake3Hasher;
use sagittarius_orderbook::{
    Action, Admitted, Asset, AssetId, Config, Exchange, Limits, Market, MarketId, OrderId, Side,
    Tif,
};
use sagittarius_types::{AccountId, Digest};

const H: Blake3Hasher = Blake3Hasher;
const ACCOUNTS: u16 = 100;
const BOOK: usize = 10_000;
const MID: u64 = 1_000_000;
const TXS_PER_BLOCK: u32 = 250;
const ACTIONS_PER_TX: usize = 4;
const BLOCKS: u64 = 200;
const TARGET: f64 = 100_000.0;

fn account(i: u16) -> AccountId {
    let mut bytes = [0u8; 32];
    bytes[..2].copy_from_slice(&i.to_be_bytes());
    bytes[31] = 1;
    AccountId::new(Digest::new(bytes))
}

/// xorshift64*: deterministic, no dependency.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn exchange() -> Exchange {
    let assets = vec![
        Asset {
            id: AssetId(0),
            symbol: b"BASE".to_vec(),
            decimals: 0,
        },
        Asset {
            id: AssetId(1),
            symbol: b"QUOTE".to_vec(),
            decimals: 0,
        },
    ];
    let market = Market {
        id: MarketId(0),
        base: AssetId(0),
        quote: AssetId(1),
        lot_size: 1,
        tick_value: 1,
        min_lots: 1,
        maker_fee_bps: 10,
        taker_fee_bps: 20,
    };
    let config = Config::new(assets, vec![market], account(u16::MAX), None, Limits::D118).unwrap();
    let mut balances: Vec<_> = (0..ACCOUNTS)
        .flat_map(|i| {
            [
                (account(i), AssetId(0), 1u64 << 40),
                (account(i), AssetId(1), 1u64 << 52),
            ]
        })
        .collect();
    balances.sort();
    Exchange::genesis(config, &H, &balances).unwrap()
}

fn resting(rng: &mut Rng) -> Action {
    let side = if rng.below(2) == 0 {
        Side::Bid
    } else {
        Side::Ask
    };
    let offset = 1 + rng.below(500);
    let price = match side {
        Side::Bid => MID - offset,
        Side::Ask => MID + offset,
    };
    Action::Place {
        market: MarketId(0),
        side,
        price,
        size: 1 + rng.below(10),
        tif: if rng.below(2) == 0 {
            Tif::Gtc
        } else {
            Tif::PostOnly
        },
    }
}

#[test]
#[ignore = "release-mode performance check (D-122)"]
fn at_least_100k_actions_per_second_on_a_10k_book() {
    let mut x = exchange();
    let mut rng = Rng(0x5A61_7474_6172_6975);
    let mut height = 0;

    // Fill the book to 10,000 resting orders.
    while x.orders(MarketId(0), Side::Bid).len() + x.orders(MarketId(0), Side::Ask).len() < BOOK {
        height += 1;
        let txs: Vec<Admitted> = (0..TXS_PER_BLOCK)
            .map(|t| Admitted {
                tx_index: t,
                sender: account(u16::try_from(t % u32::from(ACCOUNTS)).unwrap()),
                actions: (0..ACTIONS_PER_TX).map(|_| resting(&mut rng)).collect(),
            })
            .collect();
        x.execute(&H, height, &txs);
    }

    // Per block: 45% resting orders, 35% cancels of the sender's resting
    // orders, 20% IOC takers sweeping 100 ticks deep; the book stays near
    // 10,000 orders. Only `execute` is timed.
    let actions = f64::from(
        u32::try_from(BLOCKS).unwrap() * TXS_PER_BLOCK * u32::try_from(ACTIONS_PER_TX).unwrap(),
    );
    let mut elapsed = 0.0;
    let mut fills = 0usize;
    for b in 0..BLOCKS {
        let h = height + 1 + b;
        let mut live: BTreeMap<AccountId, Vec<OrderId>> = BTreeMap::new();
        for side in [Side::Bid, Side::Ask] {
            for (id, r) in x.orders(MarketId(0), side) {
                live.entry(r.owner).or_default().push(id);
            }
        }
        let mut txs = Vec::new();
        for t in 0..TXS_PER_BLOCK {
            let sender = account(u16::try_from(rng.below(u64::from(ACCOUNTS))).unwrap());
            let mut actions = Vec::new();
            for _ in 0..ACTIONS_PER_TX {
                let mine = live.entry(sender).or_default();
                actions.push(match rng.below(20) {
                    9..16 if !mine.is_empty() => {
                        let i = usize::try_from(rng.below(mine.len() as u64)).unwrap();
                        Action::Cancel {
                            market: MarketId(0),
                            order: mine.swap_remove(i),
                        }
                    }
                    16.. => {
                        let side = if rng.below(2) == 0 {
                            Side::Bid
                        } else {
                            Side::Ask
                        };
                        let price = match side {
                            Side::Bid => MID + 100,
                            Side::Ask => MID - 100,
                        };
                        Action::Place {
                            market: MarketId(0),
                            side,
                            price,
                            size: 1 + rng.below(20),
                            tif: Tif::Ioc,
                        }
                    }
                    _ => resting(&mut rng),
                });
            }
            txs.push(Admitted {
                tx_index: t,
                sender,
                actions,
            });
        }
        let start = Instant::now();
        let results = x.execute(&H, h, &txs);
        elapsed += start.elapsed().as_secs_f64();
        fills += results
            .iter()
            .flatten()
            .map(|r| match r {
                sagittarius_orderbook::ActionResult::Placed { fills, .. } => fills.len(),
                _ => 0,
            })
            .sum::<usize>();
    }
    let rate = actions / elapsed;
    let book = x.orders(MarketId(0), Side::Bid).len() + x.orders(MarketId(0), Side::Ask).len();
    assert!(
        (BOOK / 2..BOOK * 2).contains(&book),
        "the book drifted to {book} orders"
    );
    println!(
        "{actions} actions in {elapsed:.3} s: {rate:.0} actions/s; {fills} fills; book {book} orders"
    );
    x.audit().unwrap();
    assert!(rate >= TARGET, "{rate:.0} actions/s is below {TARGET}");
}
