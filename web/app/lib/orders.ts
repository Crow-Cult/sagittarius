/**
 * W3 (D-208): how far each of the trader's orders has filled, what fills
 * made it so, how big an order a share of the balance buys, the worst price
 * a market order accepts, and the trader's closed orders. Pure, so it can be
 * tested without React.
 *
 * The chain keeps only what an order has left (its state holds `remaining`,
 * D-202), so an order's original size is rebuilt: the fills the node lists
 * for the account (D-133) each name their maker order, and their cursor
 * `height.tx.action.fill` names the taker's order, so
 * `original = remaining + Σ fills`. That is the node's word (D-197), and it
 * is exact while the account's kept history (its newest 1,000 fills) holds
 * every fill of the order; when the page says it was cut, sizes are shown as
 * at least what is known.
 */
import type {
  Action,
  ActionResult,
  Entry,
  MarketUnits,
  OrderId,
  RestingOrder,
  Side,
  Trade,
} from "@sagittarius/sdk"

/** One order, across markets. */
export function orderKey(market: number, id: OrderId): string {
  return `${market}:${id.height}.${id.txIndex}.${id.actionIndex}`
}

/** The order a fill's taker placed: the action its cursor names. */
export function takerOrderOf(trade: Trade): OrderId {
  const [height, tx, action] = trade.cursor.split(".")
  return {
    height: BigInt(height ?? "0"),
    txIndex: Number(tx ?? "0"),
    actionIndex: Number(action ?? "0"),
  }
}

export interface OrderFill {
  readonly trade: Trade
  /** Whether the account's order was the resting one. */
  readonly asMaker: boolean
  /** The fee the account paid, in the asset it received. */
  readonly fee: bigint
}

export interface OrderFills {
  /** Lots filled, as far as the fills held tell. */
  readonly filled: bigint
  /** Oldest first. */
  readonly fills: readonly OrderFill[]
}

/** The account's fills, by the order of its they belong to. */
export function fillsByOrder(
  trades: readonly Trade[],
  account: string
): ReadonlyMap<string, OrderFills> {
  const out = new Map<string, OrderFill[]>()
  const add = (key: string, fill: OrderFill) => {
    const list = out.get(key) ?? []
    list.push(fill)
    out.set(key, list)
  }
  for (const trade of trades) {
    // A self-trade cancels the resting order and is no fill (D-114), so an
    // account is maker or taker of a fill, never both.
    if (trade.maker === account) {
      add(orderKey(trade.market, trade.makerOrder), {
        trade,
        asMaker: true,
        fee: trade.makerFee,
      })
    } else if (trade.taker === account) {
      add(orderKey(trade.market, takerOrderOf(trade)), {
        trade,
        asMaker: false,
        fee: trade.takerFee,
      })
    }
  }
  const result = new Map<string, OrderFills>()
  for (const [key, list] of out) {
    list.sort((a, b) => compareCursor(a.trade.cursor, b.trade.cursor))
    result.set(key, {
      filled: list.reduce((n, f) => n + f.trade.size, 0n),
      fills: list,
    })
  }
  return result
}

function compareCursor(a: string, b: string): number {
  const x = a.split(".").map(BigInt)
  const y = b.split(".").map(BigInt)
  for (let i = 0; i < Math.max(x.length, y.length); i++) {
    const d = (x[i] ?? 0n) - (y[i] ?? 0n)
    if (d !== 0n) return d < 0n ? -1 : 1
  }
  return 0
}

export interface Progress {
  readonly filled: bigint
  /** `remaining + filled`. */
  readonly original: bigint
  readonly status: "open" | "partially filled"
  /** The fills held may not be all: the numbers are lower bounds. */
  readonly atLeast: boolean
}

/** How far a resting order has filled. */
export function progress(
  order: RestingOrder,
  fills: OrderFills | undefined,
  historyCut: boolean
): Progress {
  const filled = fills?.filled ?? 0n
  return {
    filled,
    original: order.remaining + filled,
    status: filled > 0n ? "partially filled" : "open",
    atLeast: historyCut,
  }
}

/** Shares of the balance the order form offers, in basis points. */
export const SHARES = [2_500, 5_000, 7_500, 10_000] as const

/**
 * The most whole lots `share` (basis points) of the available balance pays
 * for: an ask locks `lots · lot_size` base units, a bid `quote(price, lots)`
 * (`price · lots · tick_value`) quote units (D-118). Fees are paid from what
 * the order receives (D-115), so none is set aside.
 */
export function lotsForShare(
  units: MarketUnits,
  side: Side,
  available: bigint,
  share: number,
  price: bigint | undefined
): bigint {
  const budget = (available * BigInt(share)) / 10_000n
  if (side === "ask") return budget / units.lotSize
  if (price === undefined || price <= 0n) return 0n
  return budget / (price * units.tickValue)
}

/** A slippage bound in basis points: 1% unless the trader says otherwise. */
export const DEFAULT_SLIPPAGE_BPS = 100

export function parseSlippage(text: string): number | undefined {
  if (!/^\d+(\.\d{1,2})?$/.test(text.trim())) return undefined
  const bps = Math.round(Number(text) * 100)
  return bps >= 1 && bps <= 5_000 ? bps : undefined
}

/**
 * A market order is immediate-or-cancel at the worst price the trader
 * accepts (orderbook.md): the best opposite price moved by the slippage
 * bound, in whole ticks and never past it (down for a buy, up for a sell).
 * `undefined` when the other side is empty.
 */
export function marketPrice(
  side: Side,
  best: bigint | undefined,
  slippageBps: number
): bigint | undefined {
  if (best === undefined || best <= 0n) return undefined
  const bps = BigInt(slippageBps)
  if (side === "bid") return (best * (10_000n + bps)) / 10_000n
  const worst = (best * (10_000n - bps) + 9_999n) / 10_000n
  return worst < 1n ? 1n : worst
}

export type ClosedStatus =
  | "filled"
  | "partially filled, then cancelled"
  | "cancelled"
  | "partially filled, rest cancelled"
  | "not filled, cancelled"
  | "closed"

export interface ClosedOrder {
  readonly market: number
  readonly order: OrderId
  readonly side: Side | undefined
  readonly price: bigint | undefined
  /** Known for orders sent from this browser. */
  readonly original: bigint | undefined
  readonly filled: bigint
  readonly status: ClosedStatus
  /** Chain order, for sorting: the order's place. */
  readonly key: string
}

/**
 * The trader's closed orders in a market: those this browser placed that
 * no longer rest, and those the fills name that no longer rest. The node
 * keeps no closed orders, so this is built from this browser's receipts
 * and the fills held; an order placed elsewhere shows what filled only.
 */
export function closedOrders(
  market: number,
  entries: readonly Entry<Action[]>[],
  resting: ReadonlySet<string>,
  fills: ReadonlyMap<string, OrderFills>
): ClosedOrder[] {
  const out = new Map<string, ClosedOrder>()
  for (const entry of entries) {
    if (entry.receipt?.kind !== "applied") continue
    entry.receipt.results.forEach((result: ActionResult, i: number) => {
      const action = entry.payload[i]
      if (result.kind !== "placed" || action?.kind !== "place") return
      if (action.market !== market) return
      const key = orderKey(market, result.order)
      if (resting.has(key)) return
      const known = fills.get(key)?.filled ?? 0n
      const filled = known > result.filled ? known : result.filled
      const original = action.size
      const status: ClosedStatus =
        filled >= original
          ? "filled"
          : result.end !== "done"
            ? filled > 0n
              ? "partially filled, rest cancelled"
              : "not filled, cancelled"
            : filled > 0n
              ? "partially filled, then cancelled"
              : "cancelled"
      out.set(key, {
        market,
        order: result.order,
        side: action.side,
        price: action.price,
        original,
        filled,
        status,
        key,
      })
    })
  }
  for (const [key, f] of fills) {
    if (!key.startsWith(`${market}:`) || resting.has(key) || out.has(key)) {
      continue
    }
    const first = f.fills[0]
    const trade = first?.trade
    const order = first?.asMaker ? trade?.makerOrder : trade && takerOrderOf(trade)
    if (!trade || !order) continue
    const side: Side = first.asMaker
      ? trade.takerSide === "bid"
        ? "ask"
        : "bid"
      : trade.takerSide
    out.set(key, {
      market,
      order,
      side,
      price: undefined,
      original: undefined,
      filled: f.filled,
      status: "closed",
      key,
    })
  }
  return [...out.values()].sort((a, b) =>
    compareCursor(
      `${b.order.height}.${b.order.txIndex}.${b.order.actionIndex}`,
      `${a.order.height}.${a.order.txIndex}.${a.order.actionIndex}`
    )
  )
}
