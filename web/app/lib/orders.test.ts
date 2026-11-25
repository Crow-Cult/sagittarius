/** W3 (D-208): fills by order, progress, sizing, market prices, history. */
import { describe, expect, test } from "bun:test"
import {
  type Action,
  type Entry,
  type RestingOrder,
  type Trade,
  marketUnits,
} from "@sagittarius/sdk"

import {
  DEFAULT_SLIPPAGE_BPS,
  closedOrders,
  fillsByOrder,
  lotsForShare,
  marketPrice,
  orderKey,
  parseSlippage,
  progress,
  takerOrderOf,
} from "./orders"

const ME = "aa".repeat(32)
const THEM = "bb".repeat(32)
const UNITS = marketUnits(
  {
    id: 0,
    base: 0,
    quote: 1,
    lotSize: 10_000n,
    tickValue: 1n,
    minLots: 1n,
    makerFeeBps: 10,
    takerFeeBps: 20,
  },
  [
    { id: 0, symbol: "BTC", decimals: 8 },
    { id: 1, symbol: "USDC", decimals: 6 },
  ]
)

function trade(over: Partial<Trade>): Trade {
  return {
    cursor: "50.0.0.0",
    market: 0,
    taker: THEM,
    takerSide: "bid",
    maker: ME,
    makerOrder: { height: 40n, txIndex: 1, actionIndex: 0 },
    price: 6_400_000n,
    size: 1n,
    takerFee: 2n,
    makerFee: 3n,
    time: 1_000n,
    ...over,
  }
}

const resting = (remaining: bigint): RestingOrder => ({
  order: { height: 40n, txIndex: 1, actionIndex: 0 },
  market: 0,
  side: "ask",
  owner: ME,
  price: 6_400_000n,
  remaining,
})

describe("fills by order", () => {
  test("a fill names the maker's order, and its cursor the taker's", () => {
    expect(takerOrderOf(trade({ cursor: "77.3.2.5" }))).toEqual({
      height: 77n,
      txIndex: 3,
      actionIndex: 2,
    })
    const trades = [
      trade({ cursor: "52.0.0.1", size: 2n }),
      trade({ cursor: "51.0.0.0", size: 1n }),
      // As taker: the order placed by action 1 of tx 2 at height 60.
      trade({ cursor: "60.2.1.0", maker: THEM, taker: ME, takerSide: "ask", size: 4n }),
      // Someone else's fill.
      trade({ cursor: "61.0.0.0", maker: THEM, taker: THEM }),
    ]
    const by = fillsByOrder(trades, ME)
    const mine = by.get(orderKey(0, { height: 40n, txIndex: 1, actionIndex: 0 }))
    expect(mine?.filled).toBe(3n)
    expect(mine?.fills.map((f) => [f.trade.cursor, f.asMaker, f.fee])).toEqual([
      ["51.0.0.0", true, 3n],
      ["52.0.0.1", true, 3n],
    ])
    const taken = by.get(orderKey(0, { height: 60n, txIndex: 2, actionIndex: 1 }))
    expect([taken?.filled, taken?.fills[0]?.asMaker, taken?.fills[0]?.fee]).toEqual([
      4n,
      false,
      2n,
    ])
    expect(by.size).toBe(2)
    // The same ID in another market is another order.
    expect(orderKey(1, { height: 40n, txIndex: 1, actionIndex: 0 })).not.toBe(
      orderKey(0, { height: 40n, txIndex: 1, actionIndex: 0 })
    )
  })

  test("progress: remaining plus what filled, partially filled once any did", () => {
    const fills = fillsByOrder([trade({ size: 2n })], ME).get(
      orderKey(0, resting(1n).order)
    )
    expect(progress(resting(1n), fills, false)).toEqual({
      filled: 2n,
      original: 3n,
      status: "partially filled",
      atLeast: false,
    })
    expect(progress(resting(5n), undefined, true)).toEqual({
      filled: 0n,
      original: 5n,
      status: "open",
      atLeast: true,
    })
  })
})

describe("sizing", () => {
  test("a share of the balance in whole lots: base for a sell, quote at the price for a buy", () => {
    // 1 BTC is 10,000 lots of 0.0001 BTC.
    expect(lotsForShare(UNITS, "ask", 100_000_000n, 10_000, undefined)).toBe(10_000n)
    expect(lotsForShare(UNITS, "ask", 100_000_000n, 2_500, undefined)).toBe(2_500n)
    expect(lotsForShare(UNITS, "ask", 19_999n, 10_000, undefined)).toBe(1n)
    // 100 USDC at 64,000 USDC/BTC: a lot costs 6.4 USDC, so 15 lots.
    expect(lotsForShare(UNITS, "bid", 100_000_000n, 10_000, 6_400_000n)).toBe(15n)
    expect(lotsForShare(UNITS, "bid", 100_000_000n, 5_000, 6_400_000n)).toBe(7n)
    // A buy needs a price.
    expect(lotsForShare(UNITS, "bid", 100_000_000n, 10_000, undefined)).toBe(0n)
    expect(lotsForShare(UNITS, "bid", 0n, 10_000, 6_400_000n)).toBe(0n)
  })
})

describe("market orders", () => {
  test("the worst accepted price: best moved by the bound, in whole ticks, never past it", () => {
    expect(DEFAULT_SLIPPAGE_BPS).toBe(100)
    // Buy at most 1% above the best ask, rounded down.
    expect(marketPrice("bid", 6_400_000n, 100)).toBe(6_464_000n)
    expect(marketPrice("bid", 999n, 100)).toBe(1_008n)
    // Sell at least 1% below the best bid, rounded up.
    expect(marketPrice("ask", 6_400_000n, 100)).toBe(6_336_000n)
    expect(marketPrice("ask", 999n, 100)).toBe(990n)
    expect(marketPrice("ask", 1n, 5_000)).toBe(1n)
    expect(marketPrice("bid", undefined, 100)).toBeUndefined()
  })

  test("slippage is a percentage with at most two decimals, from 0.01% to 50%", () => {
    expect(parseSlippage("1")).toBe(100)
    expect(parseSlippage("0.5")).toBe(50)
    expect(parseSlippage(" 2.25 ")).toBe(225)
    for (const bad of ["0", "50.01", "-1", "1.234", "abc", ""]) {
      expect(parseSlippage(bad)).toBeUndefined()
    }
  })
})

describe("closed orders", () => {
  const place = (size: bigint, tif: "gtc" | "ioc" = "gtc"): Action => ({
    kind: "place",
    market: 0,
    side: "ask",
    price: 6_400_000n,
    size,
    tif,
  })
  function sent(
    id: number,
    action: Action,
    result: { order: [bigint, number]; filled: bigint; rested: bigint; end: "done" | "ioc-cancelled" }
  ): Entry<Action[]> {
    return {
      id,
      payload: [action],
      nonce: BigInt(id),
      state: "done",
      attempts: 1,
      txId: undefined,
      error: undefined,
      fills: undefined,
      receipt: {
        kind: "applied",
        results: [
          {
            kind: "placed",
            order: { height: result.order[0], txIndex: result.order[1], actionIndex: 0 },
            filled: result.filled,
            rested: result.rested,
            fills: [],
            end: result.end,
          },
        ],
      },
    }
  }

  test("each way an order closes, newest first; resting ones are not closed", () => {
    const entries = [
      sent(1, place(3n), { order: [10n, 0], filled: 0n, rested: 3n, end: "done" }),
      sent(2, place(2n), { order: [11n, 0], filled: 0n, rested: 2n, end: "done" }),
      sent(3, place(4n, "ioc"), { order: [12n, 0], filled: 1n, rested: 0n, end: "ioc-cancelled" }),
      sent(4, place(2n, "ioc"), { order: [13n, 0], filled: 0n, rested: 0n, end: "ioc-cancelled" }),
      sent(5, place(5n), { order: [14n, 0], filled: 0n, rested: 5n, end: "done" }),
      sent(6, place(1n), { order: [15n, 0], filled: 0n, rested: 1n, end: "done" }),
    ]
    // Order 10 filled 3 of 3 later; 11 filled 1 then was cancelled; 14
    // rests still; 15 was cancelled untouched.
    const fills = fillsByOrder(
      [
        trade({ cursor: "20.0.0.0", makerOrder: { height: 10n, txIndex: 0, actionIndex: 0 }, size: 3n }),
        trade({ cursor: "21.0.0.0", makerOrder: { height: 11n, txIndex: 0, actionIndex: 0 }, size: 1n }),
        // An order placed elsewhere, filled as taker, no longer resting.
        trade({ cursor: "30.1.0.0", maker: THEM, taker: ME, takerSide: "bid", size: 2n }),
      ],
      ME
    )
    const resting = new Set([orderKey(0, { height: 14n, txIndex: 0, actionIndex: 0 })])
    const closed = closedOrders(0, entries, resting, fills)
    expect(closed.map((c) => [String(c.order.height), c.status, c.filled, c.original])).toEqual([
      ["30", "closed", 2n, undefined],
      ["15", "cancelled", 0n, 1n],
      ["13", "not filled, cancelled", 0n, 2n],
      ["12", "partially filled, rest cancelled", 1n, 4n],
      ["11", "partially filled, then cancelled", 1n, 2n],
      ["10", "filled", 3n, 3n],
    ])
    expect(closed[0]?.side).toBe("bid")
    // Another market's orders are not listed.
    expect(closedOrders(1, entries, resting, fills)).toEqual([])
  })
})
