//! Order-book reads (D-131 to D-134): answered by the event loop from the
//! executor's live state and the recent-fill log, bounded, and stamped with
//! the executed height, its state root and the highest certified height.

use sagittarius_orderbook::{
    Cursor, Exchange, MarketId, OrderId, OrderView, Page, Side, Trade, TradeLog,
};
use sagittarius_types::{AccountId, Digest};
use serde_json::{Value, json};

use crate::api::hex;

/// Page size and book depth when a request names none, and their caps.
pub const DEFAULT_PAGE: usize = 100;
pub const MAX_PAGE: usize = 1_000;
pub const DEFAULT_DEPTH: usize = 50;
pub const MAX_DEPTH: usize = 1_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Read {
    Markets,
    Book {
        market: MarketId,
        depth: usize,
    },
    Order(OrderId),
    Account(AccountId),
    AccountOrders {
        account: AccountId,
        after: Option<OrderId>,
        limit: usize,
    },
    AccountTrades {
        account: AccountId,
        limit: usize,
    },
    Trades {
        market: MarketId,
        after: Option<Cursor>,
        limit: usize,
    },
    /// D-222: a validator's registration, bond, unbonding funds and offence.
    Validator(sagittarius_types::ValidatorId),
}

/// What a read sees.
pub(crate) struct View<'a> {
    pub exchange: Option<&'a Exchange>,
    pub trades: &'a TradeLog,
    pub height: u64,
    pub state_root: Option<Digest>,
    pub certified: u64,
    /// The executed epoch's set and the pending one (D-161), on version 2.
    pub sets: Option<(
        &'a [sagittarius_types::ValidatorEntry],
        Option<&'a [sagittarius_types::ValidatorEntry]>,
    )>,
    /// The latest executed block's time.
    pub time: u64,
}

/// D-222: `GET /validator/{id}`.
fn validator_json(
    view: &View<'_>,
    x: &Exchange,
    v: sagittarius_types::ValidatorId,
) -> (u16, Value) {
    let Some(bonding) = x.config().bonding() else {
        return (
            404,
            json!({ "error": "bonds need protocol version 5 (D-220)" }),
        );
    };
    let (current, pending) = view.sets.unwrap_or((&[], None));
    let member = current.iter().any(|e| e.id == v);
    let next = pending.is_some_and(|p| p.iter().any(|e| e.id == v));
    let caught = x.caught(&v);
    let frozen_until = caught.filter(|c| c.offence_time != 0).map(|c| {
        c.offence_time
            .saturating_add(2 * bonding.evidence_window_ms)
    });
    let unbonding: Vec<Value> = x
        .unbonding_of(&v)
        .iter()
        .map(|&(at, amount)| {
            let due = x.release_time(&v, at).max(frozen_until.unwrap_or(0));
            json!({
                "requested_at": at,
                "amount": amount,
                // Not before then; never while a member or frozen (D-220).
                "releases_at": due,
            })
        })
        .collect();
    (
        200,
        json!({
            "validator": hex(v.as_bytes()),
            "operator": x.operator(&v).map(|o| hex(o.as_bytes())),
            "bonded": x.bonded(&v),
            "unbonding": unbonding,
            "served_until": x.served_until(&v),
            "member": member,
            "pending": next,
            "caught": caught.map(|c| json!({
                "epoch": c.epoch,
                "power": c.power,
                "total": c.total,
                "offence_time": c.offence_time,
                "base": c.base,
                "rate_ppb": c.rate_ppb,
                "slashed": c.slashed,
                "frozen_until": frozen_until,
            })),
            "bond_asset": bonding.asset.0,
            "min_bond": bonding.min_bond,
            "time": view.time,
        }),
    )
}

/// `h.t.a`, the form order IDs take in paths and cursors.
pub fn order_id_text(id: OrderId) -> String {
    format!("{}.{}.{}", id.height, id.tx_index, id.action_index)
}

pub fn parse_order_id(text: &str) -> Option<OrderId> {
    let parts: Vec<&str> = text.split('.').collect();
    let [h, t, a] = parts.as_slice() else {
        return None;
    };
    Some(OrderId::new(
        h.parse().ok()?,
        t.parse().ok()?,
        a.parse().ok()?,
    ))
}

fn side(side: Side) -> &'static str {
    match side {
        Side::Bid => "bid",
        Side::Ask => "ask",
    }
}

fn order_json(id: OrderId, o: &OrderView) -> Value {
    json!({
        "order": order_id_text(id),
        "market": o.market.0,
        "side": side(o.side),
        "owner": hex(o.owner.as_bytes()),
        "price": o.price,
        "remaining": o.remaining,
    })
}

fn trade_json(t: &Trade) -> Value {
    json!({
        "cursor": t.cursor.to_string(),
        "market": t.market.0,
        "taker": hex(t.taker.as_bytes()),
        "taker_side": side(t.taker_side),
        "maker": hex(t.maker.as_bytes()),
        "maker_order": order_id_text(t.maker_order),
        "price": t.price,
        "size": t.size,
        "taker_fee": t.taker_fee,
        "maker_fee": t.maker_fee,
        "time": t.time,
    })
}

fn page_json(page: &Page, after: Option<Cursor>) -> Value {
    let next = page
        .trades
        .last()
        .map(|t| t.cursor)
        .or(after)
        .map(|c| c.to_string());
    json!({
        "trades": page.trades.iter().map(trade_json).collect::<Vec<_>>(),
        "next": next,
        "truncated": page.truncated,
    })
}

/// The answer to `read`: an HTTP status and a JSON body.
#[allow(clippy::too_many_lines)] // one match over the read kinds
pub(crate) fn answer(view: &View<'_>, read: &Read) -> (u16, Value) {
    let Some(x) = view.exchange else {
        return (
            404,
            json!({ "error": "this chain does not run the exchange" }),
        );
    };
    let (code, mut body) = match read {
        Read::Markets => (
            200,
            json!({
                "assets": x.config().assets().map(|a| json!({
                    "id": a.id.0,
                    "symbol": String::from_utf8_lossy(&a.symbol),
                    "decimals": a.decimals,
                })).collect::<Vec<_>>(),
                "markets": x.config().markets().map(|m| json!({
                    "id": m.id.0,
                    "base": m.base.0,
                    "quote": m.quote.0,
                    "lot_size": m.lot_size,
                    "tick_value": m.tick_value,
                    "min_lots": m.min_lots,
                    "maker_fee_bps": m.maker_fee_bps,
                    "taker_fee_bps": m.taker_fee_bps,
                })).collect::<Vec<_>>(),
            }),
        ),
        Read::Book { market, depth } => {
            if x.config().market(*market).is_none() {
                (404, json!({ "error": "unknown market" }))
            } else {
                (
                    200,
                    json!({
                        "market": market.0,
                        "bids": x.depth_top(*market, Side::Bid, *depth),
                        "asks": x.depth_top(*market, Side::Ask, *depth),
                    }),
                )
            }
        }
        Read::Order(id) => match x.order(*id) {
            Some(o) => (200, order_json(*id, &o)),
            None => (
                404,
                json!({ "order": order_id_text(*id), "status": "not resting" }),
            ),
        },
        Read::Account(account) => (
            200,
            json!({
                "account": hex(account.as_bytes()),
                "nonce": x.nonce(account),
                "open_orders": x.open_orders(account),
                "balances": x.balances_of(account).iter().map(|(asset, b)| json!({
                    "asset": asset.0,
                    "available": b.available,
                    "locked": b.locked,
                })).collect::<Vec<_>>(),
                // D-214: a wallet account's agent keys (D-212), expired ones
                // included until the wallet approves another.
                "agents": x.agents_of(account).iter().map(|(key, r)| json!({
                    "key": hex(key.as_bytes()),
                    "name": String::from_utf8_lossy(&r.name),
                    "approval": r.approval,
                    "expires_at": r.expires_at,
                    "nonce": r.nonce,
                })).collect::<Vec<_>>(),
            }),
        ),
        Read::AccountOrders {
            account,
            after,
            limit,
        } => {
            let orders = x.orders_of(account, *after, *limit);
            let next = (orders.len() == *limit)
                .then(|| orders.last().map(|(id, _)| order_id_text(*id)))
                .flatten();
            (
                200,
                json!({
                    "account": hex(account.as_bytes()),
                    "orders": orders.iter().map(|(id, o)| order_json(*id, o)).collect::<Vec<_>>(),
                    "next": next,
                }),
            )
        }
        Read::AccountTrades { account, limit } => {
            let mut body = page_json(&view.trades.account(account, *limit), None);
            body["account"] = json!(hex(account.as_bytes()));
            (200, body)
        }
        Read::Trades {
            market,
            after,
            limit,
        } => {
            if x.config().market(*market).is_none() {
                (404, json!({ "error": "unknown market" }))
            } else {
                let mut body = page_json(&view.trades.market(*market, *after, *limit), *after);
                body["market"] = json!(market.0);
                (200, body)
            }
        }
        Read::Validator(v) => validator_json(view, x, *v),
    };
    body["height"] = json!(view.height);
    body["state_root"] = json!(view.state_root.map(|r| hex(r.as_bytes())));
    body["certified"] = json!(view.certified);
    (code, body)
}
