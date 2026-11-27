//! Recomputes `vectors/orderbook.txt`, which the independent Python
//! generator (`tools/vectors/gen.py`) writes from `docs/orderbook.md`
//! (D-121), including one block worked by hand.

use sagittarius_config::Application;
use sagittarius_crypto::Blake3Hasher;
use sagittarius_orderbook::{
    Action, ActionResult, Admitted, Asset, AssetId, Body, Config, Exchange, Limits, Market,
    MarketId, OrderId, Reason, Side, Tif, element,
};
use sagittarius_orderbook::{ExchangeGenesis, ExchangeReceipt, GenesisBalance};
use sagittarius_testkit::TestNetwork;
use sagittarius_types::{AccountId, Digest, Encode, ProtocolLimits, Timing};

const VECTORS: &str = include_str!("vectors/orderbook.txt");
const H: Blake3Hasher = Blake3Hasher;

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

fn account(byte: u8) -> AccountId {
    AccountId::new(Digest::new([byte; 32]))
}

const BTC: AssetId = AssetId(0);
const USDC: AssetId = AssetId(1);
const MARKET: MarketId = MarketId(0);

fn place(side: Side, price: u64, lots: u64, tif: Tif) -> Action {
    Action::Place {
        market: MARKET,
        side,
        price,
        size: lots,
        tif,
    }
}

/// Follows `build_orderbook` in `gen.py` step for step.
#[allow(clippy::too_many_lines)]
fn compute() -> Vec<(&'static str, Vec<u8>)> {
    let mut out: Vec<(&'static str, Vec<u8>)> = Vec::new();
    let mut emit = |name, value: Vec<u8>| out.push((name, value));
    let (a, b, fees) = (account(0x0A), account(0x0B), account(0x0F));

    let assets = vec![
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
    ];
    let market = Market {
        id: MARKET,
        base: BTC,
        quote: USDC,
        lot_size: 10_000,
        tick_value: 1,
        min_lots: 1,
        maker_fee_bps: 10,
        taker_fee_bps: 20,
    };
    emit("ob_asset_btc", assets[0].to_canonical_bytes());
    emit("ob_asset_usdc", assets[1].to_canonical_bytes());
    emit("ob_market", market.to_canonical_bytes());

    let body = Body::new(vec![
        place(Side::Ask, 6_500_000, 2, Tif::PostOnly),
        Action::Cancel {
            market: MARKET,
            order: OrderId::new(7, 3, 1),
        },
        Action::Transfer {
            asset: USDC,
            to: b,
            amount: 5,
        },
        Action::Mint {
            asset: BTC,
            to: a,
            amount: 6,
        },
    ]);
    let bytes = body.to_canonical_bytes();
    assert_eq!(Body::decode(&bytes).unwrap(), body);
    emit("ob_body", bytes);

    emit("ob_result_done", ActionResult::Done.to_canonical_bytes());
    let reasons = [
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
    ];
    emit(
        "ob_result_reasons",
        reasons
            .iter()
            .flat_map(|r| ActionResult::Rejected(*r).to_canonical_bytes())
            .collect(),
    );

    emit("ob_element_nonce", element::nonce(&a, 1));
    emit("ob_element_balance", element::balance(&a, BTC, 970_000, 0));
    emit("ob_element_supply", element::supply(BTC, 1_000_000));
    emit(
        "ob_element_order",
        element::order(MARKET, OrderId::new(1, 2, 0), &b, Side::Bid, 6_520_000, 1),
    );

    let config = Config::new(assets, vec![market], fees, None, Limits::D118).unwrap();
    let mut x =
        Exchange::genesis(config, &H, &[(a, BTC, 1_000_000), (b, USDC, 100_000_000)]).unwrap();
    let body_a = Body::new(vec![
        place(Side::Ask, 6_500_000, 2, Tif::PostOnly),
        place(Side::Ask, 6_510_000, 1, Tif::Gtc),
    ]);
    let body_b = Body::new(vec![place(Side::Bid, 6_520_000, 4, Tif::Gtc)]);
    emit("ob_scenario_body_a", body_a.to_canonical_bytes());
    emit("ob_scenario_body_b", body_b.to_canonical_bytes());
    x.advance_nonce(a);
    x.advance_nonce(b);
    let results = x.execute(
        &H,
        1,
        &[
            Admitted {
                tx_index: 0,
                sender: a,
                actions: body_a.actions,
            },
            Admitted {
                tx_index: 2,
                sender: b,
                actions: body_b.actions,
            },
        ],
    );
    emit(
        "ob_scenario_results",
        results
            .iter()
            .flat_map(Encode::to_canonical_bytes)
            .collect(),
    );
    x.audit().unwrap();
    emit("ob_scenario_state", x.to_bytes());
    assert_eq!(x.accumulator(), &x.recompute(&H));
    emit("ob_scenario_accumulator", x.accumulator().to_bytes());

    let exchange = ExchangeGenesis {
        assets: x.config().assets().cloned().collect(),
        markets: x.config().markets().copied().collect(),
        balances: vec![
            GenesisBalance {
                account: a,
                asset: BTC,
                amount: 1_000_000,
            },
            GenesisBalance {
                account: b,
                asset: USDC,
                amount: 100_000_000,
            },
        ],
        fee_account: fees,
        faucet: None,
        bonding: None,
    };
    emit("ob_exchange_genesis", exchange.to_canonical_bytes());
    let net = TestNetwork::with_application(
        &[1, 2, 3, 4],
        Timing::DEFAULT,
        ProtocolLimits::DEFAULT,
        Application::Exchange(exchange),
    );
    emit("ob_genesis_config_v1", net.genesis().config().to_bytes());
    emit(
        "ob_chain_id_v1",
        net.genesis().chain_id().as_bytes().to_vec(),
    );
    let receipt = ExchangeReceipt::Applied(results[1].clone());
    emit("ob_receipt_applied", receipt.to_canonical_bytes());
    out
}

#[test]
fn orderbook_vectors_match_the_independent_generator() {
    let expected: Vec<(&str, &str)> = VECTORS
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .map(|l| l.split_once(' ').expect("name hex"))
        .collect();
    let computed = compute();
    let names: Vec<_> = computed.iter().map(|(n, _)| *n).collect();
    let expected_names: Vec<_> = expected.iter().map(|(n, _)| *n).collect();
    assert_eq!(names, expected_names, "vector names or order differ");
    for ((name, value), (_, want)) in computed.iter().zip(&expected) {
        assert_eq!(hex(value), *want, "vector {name}");
    }
}

/// One encoding per value for the order-book wire types (the matrix's
/// "alternate encodings" and "trailing bytes"): every single-byte change to a
/// golden body, receipt, exchange genesis or genesis configuration either
/// fails to decode or re-encodes to exactly the changed bytes, and an
/// appended byte is refused.
#[test]
fn every_golden_encoding_is_the_only_encoding_of_its_value() {
    use sagittarius_config::GenesisConfig;
    use sagittarius_types::{DecodeLimits, decode_exact};

    let limits = DecodeLimits::new(1 << 20, 1 << 16);
    let mut checked = 0;
    let mut decoded = 0;
    for line in VECTORS
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
    {
        let (name, value) = line.split_once(' ').expect("`name hex` line");
        let bytes: Vec<u8> = (0..value.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&value[i..i + 2], 16).unwrap())
            .collect();
        let decode = |b: &[u8]| -> Option<Vec<u8>> {
            match name {
                "ob_body" | "ob_scenario_body_a" | "ob_scenario_body_b" => {
                    Body::decode(b).ok().map(|v| v.to_canonical_bytes())
                }
                "ob_receipt_applied" => ExchangeReceipt::from_bytes(b)
                    .ok()
                    .map(|v| v.to_canonical_bytes()),
                "ob_exchange_genesis" => decode_exact::<ExchangeGenesis>(b, limits)
                    .ok()
                    .map(|v| v.to_canonical_bytes()),
                "ob_genesis_config_v1" => GenesisConfig::from_bytes(b).ok().map(|v| v.to_bytes()),
                _ => None,
            }
        };
        if decode(&bytes).is_none() {
            continue;
        }
        assert_eq!(
            decode(&bytes).as_deref(),
            Some(bytes.as_slice()),
            "{name} round-trips"
        );
        for i in 0..bytes.len() {
            for value in [
                bytes[i] ^ 1,
                bytes[i] ^ 0x80,
                0,
                0xff,
                bytes[i].wrapping_add(1),
            ] {
                if value == bytes[i] {
                    continue;
                }
                let mut changed = bytes.clone();
                changed[i] = value;
                if let Some(again) = decode(&changed) {
                    decoded += 1;
                    assert_eq!(again, changed, "{name}: byte {i} set to {value:#04x}");
                }
            }
        }
        let mut longer = bytes.clone();
        longer.push(0);
        assert!(decode(&longer).is_none(), "{name} accepts a trailing byte");
        checked += 1;
    }
    // Three bodies, a receipt, the exchange genesis, the genesis configuration.
    assert_eq!(checked, 6);
    assert!(
        decoded > 1_000,
        "the changes reach decodable inputs: {decoded}"
    );
}
