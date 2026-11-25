---
id: D-208
title: Orders show their fills; a market order is an IOC within a slippage bound from the best price
status: accepted
date: 2026-11-26
deciders: [maintainer]
area: web
kind: code
refines: [D-113, D-115, D-133, D-199]
supersedes: []
superseded_by: []
enforced_by:
  - web/app/lib/orders.test.ts
  - web/app/components/trade/my-orders.test.tsx
  - web/app/components/trade/order-form.test.tsx
  - web/e2e/tests/trade.spec.ts
---

# D-208: Orders show their fills; a market order is an IOC within a slippage bound from the best price

## Context and problem

The engine already fills orders partly: a good-till-cancel remainder rests,
an immediate-or-cancel remainder is cancelled (D-113), and each fill pays its
fee in the asset received (D-115). The exchange did not show any of it. An
open order listed only what it had left, a trader could not see which fills
made an order or what they cost, there was no market order, and an order
once closed disappeared. W3 adds these to the screens and the protocol does
not change. Four questions came up:

1. Where an order's original size comes from, given that its state keeps
   only `remaining` (D-202).
2. What a market order is on a chain that has only limit orders.
3. How an order is sized from the balance.
4. Where the closed orders come from, given that the node keeps none.

## Options considered

1. **Original size.**
   - a. Sum the order's fills: the account's fills (D-133) each name their
     maker order, and the cursor `height.tx.action.fill` names the taker's
     order. So `original = remaining + Σ fills`.
   - b. Keep the original size in the order's state, which is a protocol
     change.
   - c. Only for orders sent from this browser, from its receipts.
2. **Market order.**
   - a. An IOC at the best opposite price moved by a slippage bound: 1% by
     default, set from 0.01% to 50%, in whole ticks and never past the
     bound.
   - b. An IOC at the extreme price, with no bound.
   - c. A new order type in the engine.
3. **Sizing.** Shares of 25, 50, 75 and 100% of the available balance, in
   whole lots, or no sizing aid.
4. **Closed orders.** This browser's receipts plus the fills held, or a new
   node endpoint for closed orders.

## Decision

1a, 2a, 3 (the shares), and 4 (receipts plus fills): decided 2026-11-26.

- **Progress.** An open order shows `filled / original`, a progress bar, the
  status "open" or "partially filled", and its fills: time, price, size, the
  fee in the asset received, and whether the account was maker or taker. Its
  cancel button reads "Cancel rest" once part of it has filled.
- **The fills are the node's word (D-199).** The account's newest 1,000
  fills (D-133) are polled every 2 s. When the node says the list was cut, or
  the page holds 1,000 fills, the sizes are shown as at least ("≥") what is
  known.
- **Market orders.** The order form has Limit and Market. A market order is
  sent as `tif: ioc` at the worst price:
  - for a buy, `⌊best ask · (1 + bound)⌋`;
  - for a sell, `⌈best bid · (1 − bound)⌉`, at least 1.
  The form shows that price and the most the order can cost. With no
  opposite side, a market order cannot be placed.
- **Sizing.** 25, 50, 75 and 100% of the available balance in whole lots:
  - a sell locks `lots · lot_size` of the base asset;
  - a buy locks `price · lots · tick_value` of the quote asset at the limit
    price, or at the worst price for a market order.
  Fees come from what is received (D-115), so none is set aside.
- **Order history.** Closed orders are built from two sources, only when the
  whole open-order list is held, and newest first:
  - orders this browser placed that no longer rest: "filled", "partially
    filled, then cancelled", "cancelled", "partially filled, rest cancelled"
    or "not filled, cancelled";
  - orders the fills name that no longer rest: "closed", with what filled
    only.

## Consequences

- **Good.** Partial fills are visible end to end with no protocol change,
  and what is shown is what the node serves for the account.
- **Good.** A market order cannot fill past what the trader accepted, so a
  thin or moving book cannot sweep the trader's balance.
- **Bad.** Original sizes depend on the account's 1,000 newest fills. An
  account with more fills sees lower bounds, marked as such.
- **Bad.** History from receipts lasts for the page session (wallet entries
  are in memory). After a reload, or for orders placed elsewhere, history
  shows what filled ("closed"), not the size asked for. A node endpoint for
  closed orders can replace this later without changing the screens.
- **Bad.** The worst price is computed from the book as the browser last saw
  it. If the book moves first, the IOC fills less, or nothing, and the rest
  is cancelled, as D-113 says.

## Confirmation

- `web/app/lib/orders.test.ts` covers:
  - fills by order, for maker and taker;
  - progress;
  - sizing for each side;
  - the worst price's rounding and bounds;
  - the slippage parser;
  - every closed status.
- `web/app/components/trade/my-orders.test.tsx` covers:
  - progress, the fills table and "Cancel rest";
  - the history row;
  - the lower bounds for a cut history.
- `web/app/components/trade/order-form.test.tsx`:
  - a market order is sent as an IOC at the worst price;
  - an empty side disables it;
  - sizing from the balance.
- `web/e2e/tests/trade.spec.ts`, end to end on the devnet:
  - a maker rests 3 lots and a taker market-buys 2;
  - the maker's order shows 2 of 3 filled with its fill and fee;
  - the taker's order shows in history as filled;
  - the rest is cancelled and listed as closed.
