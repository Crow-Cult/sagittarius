"use client"

import type { MarketUnits } from "@sagittarius/sdk"

import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card"
import { NodesWord } from "@/components/verify/verified-mark"
import { Skeleton } from "@/components/ui/skeleton"
import { useTape } from "@/lib/queries"

import { Stamp } from "./stamp"
import { Price } from "./price"

const SHOWN = 40
const clock = new Intl.DateTimeFormat(undefined, {
  hour: "2-digit",
  minute: "2-digit",
  second: "2-digit",
  hour12: false,
})

export function TradeTape({
  market,
  units,
}: {
  market: number
  units: MarketUnits
}) {
  const tape = useTape(market)
  const data = tape.data
  const trades = data?.trades.filter((t) => t.size > 0n).slice(0, SHOWN)
  return (
    <Card className="h-full min-h-0 gap-2 overflow-hidden">
      <CardHeader className="shrink-0">
        <div className="flex w-full min-w-0 flex-col gap-1">
          <div className="flex flex-wrap items-baseline justify-between gap-x-2 gap-y-0.5">
            <CardTitle className="shrink-0">Trades</CardTitle>
            <NodesWord />
          </div>
          <Stamp stamp={data?.stamp} />
        </div>
      </CardHeader>
      <CardContent className="min-h-0 flex-1 overflow-auto px-3">
        {data?.gap ? (
          <p className="mb-1 text-xs text-muted-foreground">
            Some fills between two reads were older than the node keeps (D-134).
          </p>
        ) : null}
        {!trades ? (
          <Skeleton className="h-full min-h-40 w-full" />
        ) : trades.length === 0 ? (
          <p className="py-8 text-center text-sm text-muted-foreground">
            No trades yet.
          </p>
        ) : (
          <table className="w-full table-fixed text-xs" aria-label="Recent trades">
            <thead className="sticky top-0 bg-card">
              <tr className="text-muted-foreground">
                <th className="w-[42%] pb-1 text-left font-medium whitespace-nowrap">
                  Price ({units.quote.symbol})
                </th>
                <th className="w-[26%] pb-1 pl-2 text-right font-medium whitespace-nowrap">
                  Size ({units.base.symbol})
                </th>
                <th className="w-[32%] pb-1 pl-2 text-right font-medium whitespace-nowrap">
                  Time
                </th>
              </tr>
            </thead>
            <tbody>
              {trades.map((t) => (
                <tr key={t.cursor}>
                  <td className="py-0.5 whitespace-nowrap">
                    <Price text={units.price(t.price)} side={t.takerSide} />
                  </td>
                  <td className="py-0.5 pl-2 text-right whitespace-nowrap tabular-nums">
                    {units.size(t.size)}
                  </td>
                  <td className="py-0.5 pl-2 text-right whitespace-nowrap text-muted-foreground tabular-nums">
                    {t.time === null
                      ? "–"
                      : clock.format(new Date(Number(t.time)))}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </CardContent>
    </Card>
  )
}
