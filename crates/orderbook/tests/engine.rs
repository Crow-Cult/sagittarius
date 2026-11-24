//! E5.2: each rule of `docs/orderbook.md` on hand-checked numbers.

mod common;

use common::*;
use sagittarius_crypto::Blake3Hasher;
use sagittarius_orderbook::{
    Action, ActionResult, Balance, Body, End, Exchange, Fill, Limits, MAX_ACTIONS, Reason, Side,
    Tif, fee,
};
use sagittarius_types::{DecodeError, Encode};

const H: Blake3Hasher = Blake3Hasher;
const FUNDS: u64 = 1_000_000_000;

fn bal(x: &Exchange, n: u8, asset: sagittarius_orderbook::AssetId) -> Balance {
    x.balance(&account(n), asset)
}

fn check(x: &Exchange) {
    x.audit().expect("invariants hold");
    assert_eq!(x.accumulator(), &x.recompute(&H));
    assert_eq!(x.tree(), &x.recompute_tree(&H));
    assert_eq!(x.pending(), 0);
}

#[test]
fn a_taker_fills_at_the_resting_price_pays_fees_and_rests_the_rest() {
    let mut x = funded(Limits::D118, FUNDS);
    let r = x.execute(&H, 1, &[tx(0, 1, vec![gtc(Side::Ask, 6_500_000, 2)])]);
    assert_eq!(
        r[0][0],
        ActionResult::Placed {
            order: id(1, 0, 0),
            filled: 0,
            rested: 2,
            fills: vec![],
            end: End::Done
        }
    );
    assert_eq!(
        bal(&x, 1, BTC),
        Balance {
            available: FUNDS - 20_000,
            locked: 20_000
        }
    );

    let r = x.execute(&H, 2, &[tx(0, 2, vec![gtc(Side::Bid, 6_600_000, 3)])]);
    assert_eq!(
        r[0][0],
        ActionResult::Placed {
            order: id(2, 0, 0),
            filled: 2,
            rested: 1,
            fills: vec![Fill {
                maker_order: id(1, 0, 0),
                maker: account(1),
                price: 6_500_000,
                size: 2,
                taker_fee: 40,
                maker_fee: 13_000,
            }],
            end: End::Done
        }
    );
    // Taker: paid 13,000,000 for 20,000 base units less a 40-unit fee; the
    // 200,000 reserved above the fill price came back; one lot rests.
    assert_eq!(
        bal(&x, 2, BTC),
        Balance {
            available: FUNDS + 19_960,
            locked: 0
        }
    );
    assert_eq!(
        bal(&x, 2, USDC),
        Balance {
            available: FUNDS - 13_000_000 - 6_600_000,
            locked: 6_600_000
        }
    );
    assert_eq!(
        bal(&x, 1, BTC),
        Balance {
            available: FUNDS - 20_000,
            locked: 0
        }
    );
    assert_eq!(bal(&x, 1, USDC).available, FUNDS + 12_987_000);
    assert_eq!(bal(&x, FEES, BTC).available, 40);
    assert_eq!(bal(&x, FEES, USDC).available, 13_000);
    assert_eq!(x.depth(BTC_USDC, Side::Bid), vec![(6_600_000, 1)]);
    assert!(x.depth(BTC_USDC, Side::Ask).is_empty());
    assert_eq!(x.open_orders(&account(1)), 0);
    assert_eq!(x.open_orders(&account(2)), 1);
    check(&x);
}

#[test]
fn an_ask_taker_pays_the_fee_in_quote_and_the_maker_in_base() {
    let mut x = funded(Limits::D118, FUNDS);
    x.execute(
        &H,
        1,
        &[tx(0, 1, vec![place(ETH_USDC, Side::Bid, 50, 4, Tif::Gtc)])],
    );
    let r = x.execute(
        &H,
        2,
        &[tx(0, 2, vec![place(ETH_USDC, Side::Ask, 40, 3, Tif::Ioc)])],
    );
    // 3 lots of 3 units at 50 ticks of 7: base 9, quote 1,050.
    let quote = 50 * 3 * 7;
    let taker_fee = fee(quote, 35);
    assert_eq!(taker_fee, 4);
    assert_eq!(
        r[0][0],
        ActionResult::Placed {
            order: id(2, 0, 0),
            filled: 3,
            rested: 0,
            fills: vec![Fill {
                maker_order: id(1, 0, 0),
                maker: account(1),
                price: 50,
                size: 3,
                taker_fee,
                maker_fee: 0,
            }],
            end: End::Done
        }
    );
    assert_eq!(bal(&x, 2, USDC).available, FUNDS + quote - taker_fee);
    assert_eq!(bal(&x, 2, ETH).available, FUNDS - 9);
    assert_eq!(bal(&x, 1, ETH).available, FUNDS + 9);
    assert_eq!(
        bal(&x, 1, USDC),
        Balance {
            available: FUNDS - 50 * 4 * 7,
            locked: 50 * 7
        }
    );
    check(&x);
}

#[test]
fn best_price_first_then_oldest() {
    let mut x = funded(Limits::D118, FUNDS);
    x.execute(
        &H,
        1,
        &[
            tx(0, 1, vec![gtc(Side::Ask, 102, 1)]),
            tx(1, 2, vec![gtc(Side::Ask, 101, 1)]),
            tx(2, 3, vec![gtc(Side::Ask, 101, 1)]),
        ],
    );
    let r = x.execute(&H, 2, &[tx(0, 4, vec![gtc(Side::Bid, 102, 3)])]);
    let ActionResult::Placed { fills, .. } = &r[0][0] else {
        panic!("placed");
    };
    let makers: Vec<_> = fills.iter().map(|f| (f.maker_order, f.price)).collect();
    assert_eq!(
        makers,
        vec![(id(1, 1, 0), 101), (id(1, 2, 0), 101), (id(1, 0, 0), 102)]
    );
    check(&x);
}

#[test]
fn post_only_rests_before_takers_of_the_same_block() {
    let mut x = funded(Limits::D118, FUNDS);
    let r = x.execute(
        &H,
        1,
        &[
            tx(0, 2, vec![place(BTC_USDC, Side::Bid, 100, 1, Tif::Ioc)]),
            tx(
                1,
                1,
                vec![place(BTC_USDC, Side::Ask, 100, 1, Tif::PostOnly)],
            ),
        ],
    );
    assert!(matches!(
        &r[0][0],
        ActionResult::Placed { filled: 1, fills, .. } if fills[0].maker_order == id(1, 1, 0)
    ));
    assert!(matches!(r[1][0], ActionResult::Placed { rested: 1, .. }));
    // A post-only order that would cross is refused.
    x.execute(&H, 2, &[tx(0, 1, vec![gtc(Side::Ask, 100, 1)])]);
    let r = x.execute(
        &H,
        3,
        &[tx(
            0,
            2,
            vec![place(BTC_USDC, Side::Bid, 100, 1, Tif::PostOnly)],
        )],
    );
    assert_eq!(r[0][0], ActionResult::Rejected(Reason::WouldTake));
    check(&x);
}

#[test]
fn cancels_run_before_takers_of_the_same_block() {
    let mut x = funded(Limits::D118, FUNDS);
    x.execute(&H, 1, &[tx(0, 1, vec![gtc(Side::Ask, 100, 1)])]);
    let before = bal(&x, 2, USDC);
    let r = x.execute(
        &H,
        2,
        &[
            tx(0, 2, vec![place(BTC_USDC, Side::Bid, 100, 1, Tif::Ioc)]),
            tx(
                1,
                1,
                vec![Action::Cancel {
                    market: BTC_USDC,
                    order: id(1, 0, 0),
                }],
            ),
        ],
    );
    assert_eq!(r[1][0], ActionResult::Done);
    assert_eq!(
        r[0][0],
        ActionResult::Placed {
            order: id(2, 0, 0),
            filled: 0,
            rested: 0,
            fills: vec![],
            end: End::IocCancelled
        }
    );
    assert_eq!(bal(&x, 2, USDC), before);
    assert_eq!(bal(&x, 1, BTC).locked, 0);
    // A cancel of an order placed in the same block runs first: unknown.
    let r = x.execute(
        &H,
        3,
        &[tx(
            0,
            1,
            vec![
                gtc(Side::Ask, 100, 1),
                Action::Cancel {
                    market: BTC_USDC,
                    order: id(3, 0, 0),
                },
            ],
        )],
    );
    assert_eq!(r[0][1], ActionResult::Rejected(Reason::UnknownOrder));
    assert!(matches!(r[0][0], ActionResult::Placed { rested: 1, .. }));
    check(&x);
}

#[test]
fn a_self_trade_cancels_the_resting_order_and_matching_goes_on() {
    let mut x = funded(Limits::D118, FUNDS);
    x.execute(
        &H,
        1,
        &[
            tx(0, 1, vec![gtc(Side::Ask, 100, 1)]),
            tx(1, 2, vec![gtc(Side::Ask, 101, 1)]),
        ],
    );
    let r = x.execute(&H, 2, &[tx(0, 1, vec![gtc(Side::Bid, 101, 2)])]);
    assert_eq!(
        r[0][0],
        ActionResult::Placed {
            order: id(2, 0, 0),
            filled: 1,
            rested: 1,
            fills: vec![
                Fill {
                    maker_order: id(1, 0, 0),
                    maker: account(1),
                    price: 100,
                    size: 0,
                    taker_fee: 0,
                    maker_fee: 0,
                },
                Fill {
                    maker_order: id(1, 1, 0),
                    maker: account(2),
                    price: 101,
                    size: 1,
                    taker_fee: 20,
                    maker_fee: 1,
                },
            ],
            end: End::Done
        }
    );
    assert!(x.order(id(1, 0, 0)).is_none());
    assert_eq!(bal(&x, 1, BTC).locked, 0);
    check(&x);
}

#[test]
fn the_match_limit_cancels_the_remainder() {
    let limits = Limits {
        match_limit: 2,
        ..Limits::D118
    };
    let mut x = funded(limits, FUNDS);
    x.execute(
        &H,
        1,
        &[tx(
            0,
            1,
            vec![
                gtc(Side::Ask, 100, 1),
                gtc(Side::Ask, 101, 1),
                gtc(Side::Ask, 102, 1),
            ],
        )],
    );
    let r = x.execute(&H, 2, &[tx(0, 2, vec![gtc(Side::Bid, 105, 3)])]);
    assert!(matches!(
        r[0][0],
        ActionResult::Placed {
            filled: 2,
            rested: 0,
            end: End::MatchLimit,
            ..
        }
    ));
    assert_eq!(x.depth(BTC_USDC, Side::Ask), vec![(102, 1)]);
    assert_eq!(bal(&x, 2, USDC).locked, 0);
    check(&x);
}

#[test]
fn caps_limit_resting_orders_but_not_ioc() {
    let limits = Limits {
        max_open_per_account: 2,
        max_orders_per_side: 3,
        match_limit: 1_000,
    };
    let mut x = funded(limits, FUNDS);
    let r = x.execute(
        &H,
        1,
        &[
            tx(
                0,
                1,
                vec![
                    gtc(Side::Bid, 10, 1),
                    gtc(Side::Bid, 11, 1),
                    gtc(Side::Bid, 12, 1),
                ],
            ),
            tx(1, 2, vec![gtc(Side::Bid, 13, 1)]),
        ],
    );
    assert_eq!(r[0][2], ActionResult::Rejected(Reason::TooManyOrders));
    let r = x.execute(
        &H,
        2,
        &[tx(
            0,
            3,
            vec![
                gtc(Side::Bid, 14, 1),
                place(BTC_USDC, Side::Bid, 14, 1, Tif::PostOnly),
                place(BTC_USDC, Side::Bid, 14, 1, Tif::Ioc),
            ],
        )],
    );
    assert_eq!(r[0][0], ActionResult::Rejected(Reason::BookFull));
    assert_eq!(r[0][1], ActionResult::Rejected(Reason::BookFull));
    assert!(matches!(
        r[0][2],
        ActionResult::Placed {
            end: End::IocCancelled,
            ..
        }
    ));
    check(&x);
}

#[test]
fn rejected_actions_change_nothing() {
    let mut x = funded(Limits::D118, 1_000_000);
    x.execute(&H, 1, &[tx(0, 1, vec![gtc(Side::Ask, 100, 1)])]);
    let before = x.to_bytes();
    let cases = [
        (
            place(
                sagittarius_orderbook::MarketId(9),
                Side::Bid,
                1,
                1,
                Tif::Gtc,
            ),
            Reason::UnknownMarket,
        ),
        (gtc(Side::Bid, 0, 1), Reason::TooSmall),
        (place(ETH_USDC, Side::Bid, 1, 1, Tif::Gtc), Reason::TooSmall),
        (gtc(Side::Bid, u64::MAX, 2), Reason::Overflow),
        (gtc(Side::Ask, 100, u64::MAX), Reason::Overflow),
        (
            place(ETH_USDC, Side::Bid, u64::MAX / 7 + 1, 2, Tif::Gtc),
            Reason::Overflow,
        ),
        (gtc(Side::Bid, 2_000_000, 1), Reason::InsufficientBalance),
        (
            place(BTC_USDC, Side::Bid, 100, 1, Tif::PostOnly),
            Reason::WouldTake,
        ),
        (
            Action::Cancel {
                market: BTC_USDC,
                order: id(1, 0, 0),
            },
            Reason::NotOwner,
        ),
        (
            Action::Cancel {
                market: ETH_USDC,
                order: id(1, 0, 0),
            },
            Reason::UnknownOrder,
        ),
        (
            Action::Transfer {
                asset: sagittarius_orderbook::AssetId(7),
                to: account(1),
                amount: 1,
            },
            Reason::UnknownAsset,
        ),
        (
            Action::Transfer {
                asset: BTC,
                to: account(1),
                amount: 0,
            },
            Reason::ZeroAmount,
        ),
        (
            Action::Transfer {
                asset: BTC,
                to: account(1),
                amount: 1_000_001,
            },
            Reason::InsufficientBalance,
        ),
        (
            Action::Mint {
                asset: BTC,
                to: account(2),
                amount: 1,
            },
            Reason::Unauthorized,
        ),
    ];
    for (height, (action, reason)) in (2..).zip(cases) {
        let r = x.execute(&H, height, &[tx(0, 2, vec![action.clone()])]);
        assert_eq!(r[0][0], ActionResult::Rejected(reason), "{action:?}");
        assert_eq!(x.to_bytes(), before, "{action:?} changed the state");
    }
    check(&x);
}

#[test]
fn transfers_and_the_faucet_conserve_supply() {
    let mut x = funded(Limits::D118, 1_000);
    let mint = |asset, to, amount| Action::Mint {
        asset,
        to: account(to),
        amount,
    };
    let r = x.execute(
        &H,
        1,
        &[
            tx(
                0,
                FAUCET,
                vec![mint(USDC, 5, 500), mint(USDC, 5, u64::MAX), mint(ETH, 5, 0)],
            ),
            tx(
                1,
                1,
                vec![
                    Action::Transfer {
                        asset: BTC,
                        to: account(6),
                        amount: 400,
                    },
                    Action::Transfer {
                        asset: BTC,
                        to: account(1),
                        amount: 600,
                    },
                ],
            ),
        ],
    );
    assert_eq!(
        r[0],
        vec![
            ActionResult::Done,
            ActionResult::Rejected(Reason::Overflow),
            ActionResult::Rejected(Reason::ZeroAmount)
        ]
    );
    assert_eq!(r[1], vec![ActionResult::Done, ActionResult::Done]);
    assert_eq!(x.supply_of(USDC), 4_500);
    assert_eq!(bal(&x, 5, USDC).available, 500);
    assert_eq!(bal(&x, 6, BTC).available, 400);
    assert_eq!(bal(&x, 1, BTC).available, 600);
    check(&x);
}

#[test]
fn snapshots_round_trip_and_reject_non_canonical_bytes() {
    let mut x = funded(Limits::D118, FUNDS);
    x.advance_nonce(account(1));
    x.execute(
        &H,
        1,
        &[
            tx(0, 1, vec![gtc(Side::Ask, 100, 3), gtc(Side::Bid, 90, 2)]),
            tx(1, 2, vec![gtc(Side::Bid, 100, 1)]),
        ],
    );
    let bytes = x.to_bytes();
    let back = Exchange::from_bytes(x.config().clone(), &H, &bytes).unwrap();
    assert_eq!(back.to_bytes(), bytes);
    assert_eq!(back.accumulator(), x.accumulator());
    assert_eq!(back.tree(), x.tree());
    assert_eq!(back.nonce(&account(1)), 1);

    let mut wrong_version = bytes.clone();
    wrong_version[0] = 1;
    assert!(Exchange::from_bytes(x.config().clone(), &H, &wrong_version).is_err());
    let mut trailing = bytes.clone();
    trailing.push(0);
    assert!(Exchange::from_bytes(x.config().clone(), &H, &trailing).is_err());
    // The last order's remaining lots raised by one: its lock no longer
    // matches the account's locked balance.
    let mut forged = bytes.clone();
    let last = forged.len() - 1;
    forged[last] += 1;
    assert!(matches!(
        Exchange::from_bytes(x.config().clone(), &H, &forged),
        Err(DecodeError::Invalid(_))
    ));
}

#[test]
fn bodies_have_one_encoding() {
    let actions = vec![
        gtc(Side::Bid, 1, 2),
        Action::Cancel {
            market: BTC_USDC,
            order: id(1, 2, 3),
        },
        Action::Transfer {
            asset: USDC,
            to: account(3),
            amount: 5,
        },
        Action::Mint {
            asset: BTC,
            to: account(3),
            amount: 6,
        },
    ];
    let body = Body::new(actions.clone());
    let bytes = body.to_canonical_bytes();
    assert_eq!(Body::decode(&bytes).unwrap(), body);
    let mut trailing = bytes.clone();
    trailing.push(0);
    assert!(Body::decode(&trailing).is_err());
    let too_many = Body::new(vec![gtc(Side::Bid, 1, 1); MAX_ACTIONS as usize + 1]);
    assert!(Body::decode(&too_many.to_canonical_bytes()).is_err());
    let full = Body::new(vec![gtc(Side::Bid, 1, 1); MAX_ACTIONS as usize]);
    assert!(Body::decode(&full.to_canonical_bytes()).is_ok());
    // Side, time in force and action tags outside their range.
    let mut bad = Body::new(vec![gtc(Side::Bid, 1, 1)]).to_canonical_bytes();
    bad[4 + 1 + 4] = 2;
    assert!(Body::decode(&bad).is_err());
    let mut bad = Body::new(vec![gtc(Side::Bid, 1, 1)]).to_canonical_bytes();
    let last = bad.len() - 1;
    bad[last] = 3;
    assert!(Body::decode(&bad).is_err());
    let mut bad = Body::new(vec![gtc(Side::Bid, 1, 1)]).to_canonical_bytes();
    bad[4] = 4;
    assert!(Body::decode(&bad).is_err());
    for result in [
        ActionResult::Done,
        ActionResult::Rejected(Reason::ZeroAmount),
    ] {
        let bytes = result.to_canonical_bytes();
        assert_eq!(ActionResult::from_bytes(&bytes).unwrap(), result);
    }
}
