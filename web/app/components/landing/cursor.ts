import type { Trade } from "@sagittarius/sdk"

/** Cursors `h.t.a.f` compare as numbers, field by field. */
export function newestFirst(a: Trade, b: Trade): number {
  const x = a.cursor.split(".").map(BigInt)
  const y = b.cursor.split(".").map(BigInt)
  for (let i = 0; i < Math.max(x.length, y.length); i++) {
    const d = (y[i] ?? 0n) - (x[i] ?? 0n)
    if (d !== 0n) return d < 0n ? -1 : 1
  }
  return 0
}
