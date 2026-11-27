"use client"

import type { Level, MarketUnits } from "@sagittarius/sdk"

import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card"
import { NodesWord } from "@/components/verify/verified-mark"
import { Skeleton } from "@/components/ui/skeleton"
import { cumulative, topOfBook } from "@/lib/market-data"
import { useBook } from "@/lib/queries"

import { Stamp } from "./stamp"
import { sideColor } from "./price"

const DEPTH = 12

function Rows({
  levels,
  side,
  units,
  max,
}: {
  levels: readonly Level[]
  side: "bid" | "ask"
  units: MarketUnits
  max: bigint
}) {
  const sums = cumulative(levels)
  const rows = levels.map((level, i) => ({ level, sum: sums[i] ?? 0n }))
  // Asks read upward from the best, so the best ask sits next to the spread.
  if (side === "ask") rows.reverse()
  return rows.map(({ level, sum }) => {
    const width = max === 0n ? 0 : Number((sum * 1000n) / max) / 10
    return (
      <tr key={`${side}-${level.price}`} className="relative">
        <td className={`relative py-0.5 pr-2 tabular-nums ${sideColor(side)}`}>
          <span
            aria-hidden
            className={`absolute inset-y-0 right-0 -z-0 ${side === "bid" ? "bg-emerald-500/10" : "bg-red-500/10"}`}
            style={{ width: `${width}%`, left: "auto" }}
          />
          <span className="relative">{units.price(level.price)}</span>
        </td>
        <td className="py-0.5 pl-2 text-right whitespace-nowrap tabular-nums">
          {units.size(level.lots)}
        </td>
        <td className="py-0.5 pl-2 text-right whitespace-nowrap text-muted-foreground tabular-nums">
          {units.size(sum)}
        </td>
      </tr>
    )
  })
}

export function DepthLadder({
  market,
  units,
}: {
  market: number
  units: MarketUnits
}) {
  const book = useBook(market, DEPTH)
  const data = book.data
  const top = data ? topOfBook(data) : undefined
  const max = data
    ? [
        cumulative(data.bids).at(-1) ?? 0n,
        cumulative(data.asks).at(-1) ?? 0n,
      ].reduce((a, b) => (a > b ? a : b))
    : 0n
  return (
    <Card className="h-full min-h-0 gap-2 overflow-hidden">
      <CardHeader className="shrink-0">
        <div className="flex w-full min-w-0 flex-col gap-1">
          <div className="flex flex-wrap items-baseline justify-between gap-x-2 gap-y-0.5">
            <CardTitle className="shrink-0">Order book</CardTitle>
            <NodesWord />
          </div>
          <Stamp stamp={data} />
        </div>
      </CardHeader>
      <CardContent className="min-h-0 flex-1 overflow-auto px-3">
        {!data ? (
          <Skeleton className="h-full min-h-40 w-full" />
        ) : (
          <table className="w-full table-fixed text-xs" aria-label="Order book">
            <thead className="sticky top-0 bg-card">
              <tr className="text-muted-foreground">
                <th className="w-[46%] pb-1 text-left font-medium whitespace-nowrap">
                  Price ({units.quote.symbol})
                </th>
                <th className="w-[27%] pb-1 pl-2 text-right font-medium whitespace-nowrap">
                  Size ({units.base.symbol})
                </th>
                <th className="w-[27%] pb-1 pl-2 text-right font-medium whitespace-nowrap">
                  Total
                </th>
              </tr>
            </thead>
            <tbody>
              <Rows levels={data.asks} side="ask" units={units} max={max} />
              <tr>
                <td
                  colSpan={3}
                  className="border-y py-1 text-center text-muted-foreground tabular-nums"
                >
                  {top?.spread !== undefined
                    ? `spread ${units.price(top.spread)}`
                    : data.bids.length + data.asks.length === 0
                      ? "no orders"
                      : "one-sided book"}
                </td>
              </tr>
              <Rows levels={data.bids} side="bid" units={units} max={max} />
            </tbody>
          </table>
        )}
      </CardContent>
    </Card>
  )
}
