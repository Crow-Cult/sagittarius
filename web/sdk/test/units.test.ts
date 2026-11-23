/** Human units for the vector market: BTC (8 decimals) / USDC (6), lots of
 * 0.0001 BTC, a tick worth 0.01 USDC per BTC (docs/orderbook.md). */
import { describe, expect, test } from "bun:test"

import { exactDecimals, formatAmount, formatRatio, marketUnits } from "../src/index.ts"

const btc = { id: 0, symbol: "BTC", decimals: 8 }
const usdc = { id: 1, symbol: "USDC", decimals: 6 }
const market = {
  id: 0,
  base: 0,
  quote: 1,
  lotSize: 10_000n,
  tickValue: 1n,
  minLots: 1n,
  makerFeeBps: 10,
  takerFeeBps: 20,
}

describe("units", () => {
  test("the vector market's prices and sizes", () => {
    const u = marketUnits(market, [btc, usdc])
    expect(u.priceDecimals).toBe(2)
    expect(u.sizeDecimals).toBe(4)
    expect(u.price(6_500_000n)).toBe("65,000.00")
    expect(u.price(6_500_001n)).toBe("65,000.01")
    expect(u.priceNumber(6_510_000n)).toBe(65_100)
    expect(u.size(2n)).toBe("0.0002")
    expect(u.size(12_345n)).toBe("1.2345")
  })

  test("amounts, exact at any size", () => {
    expect(formatAmount(19_490_490n, usdc)).toBe("19.490490")
    expect(formatAmount(18_446_744_073_709_551_615n, btc)).toBe("184,467,440,737.09551615")
    expect(formatAmount(0n, { decimals: 0 })).toBe("0")
  })

  test("ratios round half up past their precision", () => {
    expect(formatRatio(1n, 3n, 2)).toBe("0.33")
    expect(formatRatio(2n, 3n, 2)).toBe("0.67")
    expect(formatRatio(1n, 8n, 2)).toBe("0.13")
    expect(formatRatio(1_234_567n, 1n, 0)).toBe("1,234,567")
    expect(exactDecimals(1n, 3n, 8)).toBe(8)
    expect(exactDecimals(1n, 100n)).toBe(2)
  })

  test("whole-unit prices and sizes parse back exactly, or are refused", () => {
    const u = marketUnits(market, [btc, usdc])
    expect(u.parsePrice("65,000.01")).toBe(6_500_001n)
    expect(u.parsePrice("65000")).toBe(6_500_000n)
    expect(u.parseSize("0.0002")).toBe(2n)
    expect(u.parseSize("1")).toBe(10_000n)
    expect(() => u.parsePrice("65000.001")).toThrow("multiple of 0.01")
    expect(() => u.parseSize("0.00015")).toThrow("multiple of 0.0001")
    for (const bad of ["", "-1", "1e3", "1.", "abc", " "]) {
      expect(() => u.parsePrice(bad)).toThrow("not a number")
    }
    expect(u.parsePrice(u.price(6_512_345n))).toBe(6_512_345n)
  })

  test("a market naming an unknown asset is refused", () => {
    expect(() => marketUnits({ ...market, quote: 9 }, [btc, usdc])).toThrow("unknown asset")
  })
})
