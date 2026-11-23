/**
 * The market screens' data rules, pure so they can be tested without React
 * (W1.4). D-182: the screens poll the node through the proxy about every
 * 500 ms, and not while the tab is hidden; the trade tape follows the D-134
 * cursor, asking only for fills after the last one it holds.
 */
import type { BookView, Stamp, Trade, TradesPage } from "@sagittarius/sdk"

/** D-182's interval. */
export const POLL_MS = 500

/** TanStack Query options for a polled read (D-182): no refetch in a hidden
 * tab (`refetchIntervalInBackground: false`), and a failed poll retried by
 * the next one rather than in a burst. */
export const polled = {
  refetchInterval: POLL_MS,
  refetchIntervalInBackground: false,
  retry: false,
  staleTime: 0,
} as const

/** Fills the tape and chart keep, newest first. The node keeps more (D-133). */
export const KEPT_TRADES = 1_000

/** Cursors `h.t.a.f` compare as numbers, field by field. */
export function compareCursor(a: string, b: string): number {
  const x = a.split(".").map(BigInt)
  const y = b.split(".").map(BigInt)
  for (let i = 0; i < Math.max(x.length, y.length); i++) {
    const d = (x[i] ?? 0n) - (y[i] ?? 0n)
    if (d !== 0n) return d < 0n ? -1 : 1
  }
  return 0
}

export interface TradeTape {
  /** Newest first, at most `KEPT_TRADES`, no cursor twice. */
  readonly trades: readonly Trade[]
  /** What to ask after next; `undefined` until a fill is seen. */
  readonly next: string | undefined
  /** The node dropped fills between two polls (D-134): the tape has a gap. */
  readonly gap: boolean
  readonly stamp: Stamp
}

/** The tape after one more page. The node answers oldest first. */
export function nextTape(
  held: TradeTape | undefined,
  page: TradesPage,
  kept = KEPT_TRADES
): TradeTape {
  const seen = new Set(held?.trades.map((t) => t.cursor))
  const fresh = page.trades.filter((t) => !seen.has(t.cursor))
  const trades = [...fresh, ...(held?.trades ?? [])]
    .sort((a, b) => compareCursor(b.cursor, a.cursor))
    .slice(0, kept)
  return {
    trades,
    next: page.next ?? held?.next,
    gap: (held?.gap ?? false) || page.truncated,
    stamp: page,
  }
}

export interface Candle {
  /** Seconds since the epoch, at the start of the candle. */
  readonly time: number
  readonly open: number
  readonly high: number
  readonly low: number
  readonly close: number
  /** Lots traded. */
  readonly volume: bigint
}

/** Candles of `seconds` from fills with a block time (version 2), oldest
 * first; `price` turns ticks into the chart's numbers. A self-trade cancel
 * (size 0, D-114) is not a trade. */
export function candles(
  trades: readonly Trade[],
  seconds: number,
  price: (ticks: bigint) => number
): Candle[] {
  const timed = trades
    .filter((t) => t.time !== null && t.size > 0n)
    .sort((a, b) => compareCursor(a.cursor, b.cursor))
  const out: Candle[] = []
  for (const t of timed) {
    const start = Math.floor(Number(t.time) / 1000 / seconds) * seconds
    const p = price(t.price)
    const last = out.at(-1)
    if (last && last.time === start) {
      out[out.length - 1] = {
        ...last,
        high: Math.max(last.high, p),
        low: Math.min(last.low, p),
        close: p,
        volume: last.volume + t.size,
      }
    } else if (!last || start > last.time) {
      out.push({
        time: start,
        open: p,
        high: p,
        low: p,
        close: p,
        volume: t.size,
      })
    }
  }
  return out
}

export interface Top {
  readonly bid: bigint | undefined
  readonly ask: bigint | undefined
  /** Ask minus bid, in ticks, when both exist. */
  readonly spread: bigint | undefined
}

export function topOfBook(book: Pick<BookView, "bids" | "asks">): Top {
  const bid = book.bids[0]?.price
  const ask = book.asks[0]?.price
  return {
    bid,
    ask,
    spread: bid !== undefined && ask !== undefined ? ask - bid : undefined,
  }
}

/** Cumulative lots by level, for the ladder's depth bars. */
export function cumulative(levels: readonly { lots: bigint }[]): bigint[] {
  let sum = 0n
  return levels.map((l) => (sum += l.lots))
}

/** How far the executed height runs ahead of the certified one (D-131). */
export function uncertified(stamp: Stamp): bigint {
  return stamp.height > stamp.certified ? stamp.height - stamp.certified : 0n
}
