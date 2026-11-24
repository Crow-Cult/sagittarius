/** W1.4's data rules: polling per D-182, the tape's cursor merge, candles. */
import { describe, expect, test } from "bun:test"

import type { Trade, TradesPage } from "@sagittarius/sdk"

import {
  POLL_MS,
  candles,
  compareCursor,
  cumulative,
  nextTape,
  polled,
  topOfBook,
  uncertified,
} from "./market-data"

const stamp = { height: 10n, stateRoot: null, certified: 10n }
function trade(
  cursor: string,
  price: bigint,
  size: bigint,
  time: bigint | null = 0n
): Trade {
  return {
    cursor,
    market: 0,
    taker: "",
    takerSide: "bid",
    maker: "",
    makerOrder: { height: 1n, txIndex: 0, actionIndex: 0 },
    price,
    size,
    takerFee: 0n,
    makerFee: 0n,
    time,
  }
}
function page(
  trades: Trade[],
  next: string | null,
  truncated = false
): TradesPage {
  return { ...stamp, trades, next, truncated }
}

describe("D-182 polling", () => {
  test("every 500 ms, never in a hidden tab", () => {
    expect(POLL_MS).toBe(500)
    expect(polled.refetchInterval).toBe(500)
    expect(polled.refetchIntervalInBackground).toBe(false)
  })
})

describe("the tape", () => {
  test("cursors compare field by field as numbers", () => {
    expect(compareCursor("9.0.0.0", "10.0.0.0")).toBe(-1)
    expect(compareCursor("10.2.0.1", "10.2.0.0")).toBe(1)
    expect(compareCursor("10.2.0.1", "10.2.0.1")).toBe(0)
  })

  test("pages merge newest first, without repeats, and follow the cursor", () => {
    const first = nextTape(
      undefined,
      page([trade("1.0.0.0", 5n, 1n), trade("2.0.0.0", 6n, 1n)], "2.0.0.0")
    )
    expect(first.trades.map((t) => t.cursor)).toEqual(["2.0.0.0", "1.0.0.0"])
    expect(first.next).toBe("2.0.0.0")
    const second = nextTape(
      first,
      page([trade("2.0.0.0", 6n, 1n), trade("10.0.0.0", 7n, 1n)], "10.0.0.0")
    )
    expect(second.trades.map((t) => t.cursor)).toEqual([
      "10.0.0.0",
      "2.0.0.0",
      "1.0.0.0",
    ])
    expect(second.next).toBe("10.0.0.0")
    const quiet = nextTape(second, page([], null))
    expect(quiet.next).toBe("10.0.0.0")
    expect(quiet.trades.length).toBe(3)
  })

  test("the tape is bounded and remembers a gap", () => {
    const many = Array.from({ length: 5 }, (_, i) =>
      trade(`${i + 1}.0.0.0`, 1n, 1n)
    )
    const tape = nextTape(undefined, page(many, "5.0.0.0"), 3)
    expect(tape.trades.map((t) => t.cursor)).toEqual([
      "5.0.0.0",
      "4.0.0.0",
      "3.0.0.0",
    ])
    const gapped = nextTape(
      tape,
      page([trade("9.0.0.0", 1n, 1n)], "9.0.0.0", true),
      3
    )
    expect(gapped.gap).toBe(true)
    expect(nextTape(gapped, page([], null), 3).gap).toBe(true)
  })
})

describe("candles", () => {
  const price = (ticks: bigint) => Number(ticks) / 100
  test("open, high, low, close and volume per interval, oldest first", () => {
    const trades = [
      trade("3.0.0.0", 120n, 1n, 61_000n),
      trade("1.0.0.0", 100n, 2n, 1_000n),
      trade("1.5.0.0", 130n, 1n, 30_000n),
      trade("2.0.0.0", 90n, 1n, 59_000n),
      trade("2.1.0.0", 0n, 0n, 59_500n),
      trade("4.0.0.0", 999n, 1n, null),
    ]
    expect(candles(trades, 60, price)).toEqual([
      { time: 0, open: 1, high: 1.3, low: 0.9, close: 0.9, volume: 4n },
      { time: 60, open: 1.2, high: 1.2, low: 1.2, close: 1.2, volume: 1n },
    ])
  })
})

describe("the book", () => {
  test("top of book, spread and cumulative depth", () => {
    const book = {
      bids: [
        { price: 99n, lots: 2n },
        { price: 98n, lots: 1n },
      ],
      asks: [{ price: 101n, lots: 5n }],
    }
    expect(topOfBook(book)).toEqual({ bid: 99n, ask: 101n, spread: 2n })
    expect(topOfBook({ bids: [], asks: book.asks })).toEqual({
      bid: undefined,
      ask: 101n,
      spread: undefined,
    })
    expect(cumulative(book.bids)).toEqual([2n, 3n])
  })

  test("the uncertified distance (D-131)", () => {
    expect(uncertified({ ...stamp, height: 17n })).toBe(7n)
    expect(uncertified(stamp)).toBe(0n)
    // A certificate received ahead of execution is not a negative distance.
    expect(uncertified({ ...stamp, certified: 12n })).toBe(0n)
  })
})
