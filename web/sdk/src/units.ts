/**
 * A market's units in human terms (docs/orderbook.md, D-112): a price is in
 * ticks, worth `tick_value` quote units per lot; a size is in lots of
 * `lot_size` base units; assets have `decimals`. So one tick of price is
 * `tick_value · 10^base_decimals / (lot_size · 10^quote_decimals)` quote per
 * whole base unit. Formatting is exact: `bigint` arithmetic, rounded half up
 * only past the precision a tick or a lot can express.
 */
import type { Asset, Market } from "./orderbook.ts"

const TEN = 10n

function pow10(n: number): bigint {
  return TEN ** BigInt(n)
}

/** `numerator / denominator` with `decimals` places, half up. */
export function formatRatio(numerator: bigint, denominator: bigint, decimals: number): string {
  if (denominator <= 0n || numerator < 0n) throw new RangeError("a non-negative ratio")
  const scaled = (numerator * pow10(decimals) * 2n + denominator) / (denominator * 2n)
  const text = scaled.toString().padStart(decimals + 1, "0")
  if (decimals === 0) return group(text)
  return `${group(text.slice(0, -decimals))}.${text.slice(-decimals)}`
}

function group(digits: string): string {
  return digits.replace(/\B(?=(\d{3})+(?!\d))/g, ",")
}

/** The fewest decimals that show `numerator / denominator` exactly, at most `max`. */
export function exactDecimals(numerator: bigint, denominator: bigint, max = 18): number {
  for (let d = 0; d <= max; d++) {
    if ((numerator * pow10(d)) % denominator === 0n) return d
  }
  return max
}

/** An asset amount in its smallest unit, as a whole-unit decimal. */
export function formatAmount(units: bigint, asset: Pick<Asset, "decimals">): string {
  return formatRatio(units, pow10(asset.decimals), asset.decimals)
}

export interface MarketUnits {
  readonly base: Asset
  readonly quote: Asset
  /** A price in ticks as quote per whole base, to a tick's precision. */
  price(ticks: bigint): string
  /** The same, as a number for charts (not exact). */
  priceNumber(ticks: bigint): number
  /** A size in lots as whole base units, to a lot's precision. */
  size(lots: bigint): string
  /** Decimals a tick and a lot need. */
  readonly priceDecimals: number
  readonly sizeDecimals: number
}

export function marketUnits(market: Market, assets: readonly Asset[]): MarketUnits {
  const base = assets.find((a) => a.id === market.base)
  const quote = assets.find((a) => a.id === market.quote)
  if (!base || !quote) throw new RangeError(`market ${market.id} names an unknown asset`)
  const priceNum = market.tickValue * pow10(base.decimals)
  const priceDen = market.lotSize * pow10(quote.decimals)
  const priceDecimals = exactDecimals(priceNum, priceDen, 8)
  const sizeDen = pow10(base.decimals)
  const sizeDecimals = exactDecimals(market.lotSize, sizeDen)
  return {
    base,
    quote,
    priceDecimals,
    sizeDecimals,
    price: (ticks) => formatRatio(ticks * priceNum, priceDen, priceDecimals),
    priceNumber: (ticks) => Number(ticks * priceNum) / Number(priceDen),
    size: (lots) => formatRatio(lots * market.lotSize, sizeDen, sizeDecimals),
  }
}
