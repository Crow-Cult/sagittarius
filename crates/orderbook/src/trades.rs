//! Recent fills, for reads (D-133, D-134).
//!
//! Derived from receipts as blocks execute; not part of the state or its
//! root. The newest [`PER_MARKET`] fills of each market and [`PER_ACCOUNT`]
//! of each account (as taker or maker) are kept. A fill's cursor is its
//! position, `height.tx_index.action_index.fill_index`, the same on every
//! node. Self-trade cancels (zero-size fills, D-114) are not trades.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::str::FromStr;

use sagittarius_types::AccountId;

use crate::action::Action;
use crate::receipt::ActionResult;
use crate::types::{MarketId, OrderId, Side};

/// Fills kept per market.
pub const PER_MARKET: usize = 10_000;
/// Fills kept per account.
pub const PER_ACCOUNT: usize = 1_000;

/// Where a fill sits in the chain; ordered as the chain is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Cursor {
    /// The taker order's position.
    pub order: OrderId,
    /// The fill's position in the taker's receipt.
    pub fill: u32,
}

impl fmt::Display for Cursor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}.{}.{}.{}",
            self.order.height, self.order.tx_index, self.order.action_index, self.fill
        )
    }
}

impl FromStr for Cursor {
    type Err = ();

    fn from_str(text: &str) -> Result<Self, ()> {
        let parts: Vec<&str> = text.split('.').collect();
        let [height, tx, action, fill] = parts.as_slice() else {
            return Err(());
        };
        Ok(Self {
            order: OrderId::new(
                height.parse().map_err(|_| ())?,
                tx.parse().map_err(|_| ())?,
                action.parse().map_err(|_| ())?,
            ),
            fill: fill.parse().map_err(|_| ())?,
        })
    }
}

/// One fill between a taker and a resting order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trade {
    pub cursor: Cursor,
    pub market: MarketId,
    pub taker: AccountId,
    pub taker_side: Side,
    pub maker: AccountId,
    pub maker_order: OrderId,
    /// The resting order's price, in ticks.
    pub price: u64,
    /// Lots.
    pub size: u64,
    pub taker_fee: u64,
    pub maker_fee: u64,
    /// The block's timestamp in milliseconds (D-138); `None` before
    /// protocol version 2.
    pub time: Option<u64>,
}

/// A page of fills.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub trades: Vec<Trade>,
    /// Fills older than kept were asked for: some were missed.
    pub truncated: bool,
}

#[derive(Clone, Debug, Default)]
pub struct TradeLog {
    markets: BTreeMap<MarketId, VecDeque<Trade>>,
    accounts: BTreeMap<AccountId, VecDeque<Trade>>,
    /// Fills recorded since the log began.
    pub recorded: u64,
}

impl TradeLog {
    pub fn new() -> Self {
        Self::default()
    }

    /// Records the fills of one admitted transaction: its sender, its
    /// actions, and their results (`ExchangeReceipt::Applied`), executed at
    /// `height` (stamped `time`, from version 2) from payload position
    /// `tx_index`.
    pub fn record(
        &mut self,
        height: u64,
        time: Option<u64>,
        tx_index: u32,
        sender: AccountId,
        actions: &[Action],
        results: &[ActionResult],
    ) {
        for (index, (action, result)) in actions.iter().zip(results).enumerate() {
            let (Action::Place { market, side, .. }, ActionResult::Placed { order, fills, .. }) =
                (action, result)
            else {
                continue;
            };
            debug_assert_eq!(
                *order,
                OrderId::new(height, tx_index, u16::try_from(index).unwrap_or(u16::MAX))
            );
            for (n, fill) in (0u32..).zip(fills) {
                if fill.size == 0 {
                    continue;
                }
                let trade = Trade {
                    cursor: Cursor {
                        order: *order,
                        fill: n,
                    },
                    market: *market,
                    taker: sender,
                    taker_side: *side,
                    maker: fill.maker,
                    maker_order: fill.maker_order,
                    price: fill.price,
                    size: fill.size,
                    taker_fee: fill.taker_fee,
                    maker_fee: fill.maker_fee,
                    time,
                };
                push(self.markets.entry(*market).or_default(), trade, PER_MARKET);
                push(self.accounts.entry(sender).or_default(), trade, PER_ACCOUNT);
                if fill.maker != sender {
                    push(
                        self.accounts.entry(fill.maker).or_default(),
                        trade,
                        PER_ACCOUNT,
                    );
                }
                self.recorded += 1;
            }
        }
    }

    /// Fills of `market` after `after`, oldest first, at most `limit`;
    /// without a cursor, the newest `limit`.
    pub fn market(&self, market: MarketId, after: Option<Cursor>, limit: usize) -> Page {
        page(self.markets.get(&market), after, limit)
    }

    /// The newest `limit` fills of `account`, oldest first.
    pub fn account(&self, account: &AccountId, limit: usize) -> Page {
        page(self.accounts.get(account), None, limit)
    }
}

fn push(queue: &mut VecDeque<Trade>, trade: Trade, cap: usize) {
    queue.push_back(trade);
    while queue.len() > cap {
        queue.pop_front();
    }
}

fn page(queue: Option<&VecDeque<Trade>>, after: Option<Cursor>, limit: usize) -> Page {
    let Some(queue) = queue else {
        return Page {
            trades: Vec::new(),
            truncated: false,
        };
    };
    match after {
        None => Page {
            trades: queue
                .iter()
                .skip(queue.len().saturating_sub(limit))
                .copied()
                .collect(),
            truncated: false,
        },
        Some(after) => {
            let start = queue.partition_point(|t| t.cursor <= after);
            // Kept fills begin after the cursor: some in between are gone.
            let truncated = start == 0 && queue.front().is_some_and(|t| t.cursor > after);
            Page {
                trades: queue.iter().skip(start).take(limit).copied().collect(),
                truncated: truncated && after != Cursor::ORIGIN,
            }
        }
    }
}

impl Cursor {
    /// Before every fill: polling from the start of what is kept.
    pub const ORIGIN: Self = Self {
        order: OrderId::new(0, 0, 0),
        fill: 0,
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::receipt::{End, Fill};
    use sagittarius_types::Digest;

    fn account(n: u8) -> AccountId {
        AccountId::new(Digest::new([n; 32]))
    }

    fn placed(order: OrderId, makers: &[(u8, u64)]) -> ActionResult {
        ActionResult::Placed {
            order,
            filled: makers.iter().map(|m| m.1).sum(),
            rested: 0,
            fills: makers
                .iter()
                .map(|&(m, size)| Fill {
                    maker_order: OrderId::new(1, 0, 0),
                    maker: account(m),
                    price: 100,
                    size,
                    taker_fee: 1,
                    maker_fee: 0,
                })
                .collect(),
            end: End::Done,
        }
    }

    fn bid() -> Action {
        Action::Place {
            market: MarketId(0),
            side: Side::Bid,
            price: 100,
            size: 5,
            tif: crate::types::Tif::Ioc,
        }
    }

    #[test]
    fn fills_are_kept_by_market_and_account_with_cursors() {
        let mut log = TradeLog::new();
        // Block 2, tx 3: two fills against accounts 1 and 2, then a
        // self-trade cancel (size 0) against account 7.
        log.record(
            2,
            Some(1_700),
            3,
            account(7),
            &[bid()],
            &[placed(OrderId::new(2, 3, 0), &[(1, 2), (2, 1), (7, 0)])],
        );
        assert_eq!(log.recorded, 2);
        let page = log.market(MarketId(0), None, 10);
        assert_eq!(page.trades.len(), 2);
        assert_eq!(page.trades[1].cursor.to_string(), "2.3.0.1");
        assert_eq!(page.trades[0].taker, account(7));
        assert_eq!(page.trades[0].time, Some(1_700));
        assert_eq!(log.account(&account(1), 10).trades.len(), 1);
        assert_eq!(log.account(&account(7), 10).trades.len(), 2);
        assert!(log.account(&account(9), 10).trades.is_empty());

        log.record(
            5,
            None,
            0,
            account(8),
            &[bid()],
            &[placed(OrderId::new(5, 0, 0), &[(1, 1)])],
        );
        let first: Cursor = "2.3.0.1".parse().unwrap();
        let next = log.market(MarketId(0), Some(first), 10);
        assert_eq!(next.trades.len(), 1);
        assert_eq!(next.trades[0].cursor.to_string(), "5.0.0.0");
        assert!(!next.truncated);
        assert_eq!(
            log.market(MarketId(0), Some(Cursor::ORIGIN), 1)
                .trades
                .len(),
            1
        );
        assert!("2.3.0".parse::<Cursor>().is_err());
        assert!("a.b.c.d".parse::<Cursor>().is_err());
    }

    #[test]
    fn history_is_bounded_and_a_stale_cursor_is_flagged() {
        let mut log = TradeLog::new();
        for h in 1..=u64::try_from(PER_MARKET).unwrap() + 5 {
            log.record(
                h,
                None,
                0,
                account(7),
                &[bid()],
                &[placed(OrderId::new(h, 0, 0), &[(1, 1)])],
            );
        }
        let all = log.market(MarketId(0), Some(Cursor::ORIGIN), usize::MAX);
        assert_eq!(all.trades.len(), PER_MARKET);
        assert_eq!(all.trades[0].cursor.order.height, 6);
        let stale = log.market(MarketId(0), Some("2.0.0.0".parse().unwrap()), 3);
        assert!(stale.truncated);
        assert_eq!(stale.trades[0].cursor.order.height, 6);
        assert_eq!(
            log.account(&account(1), usize::MAX).trades.len(),
            PER_ACCOUNT
        );
    }
}
