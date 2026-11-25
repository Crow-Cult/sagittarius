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
    <Card className="gap-2">
      <CardHeader>
        <CardTitle>Trades</CardTitle>
        <span className="flex flex-wrap items-center justify-end gap-2">
          <NodesWord />
          <Stamp stamp={data?.stamp} />
        </span>
      </CardHeader>
      <CardContent>
        {data?.gap ? (
          <p className="mb-1 text-xs text-muted-foreground">
            Some fills between two reads were older than the node keeps (D-134).
          </p>
        ) : null}
        {!trades ? (
          <Skeleton className="h-80 w-full" />
        ) : trades.length === 0 ? (
          <p className="py-8 text-center text-sm text-muted-foreground">
            No trades yet.
          </p>
        ) : (
          <table className="w-full text-xs" aria-label="Recent trades">
            <thead>
              <tr className="text-muted-foreground">
                <th className="pb-1 text-left font-medium">
                  Price ({units.quote.symbol})
                </th>
                <th className="pb-1 text-right font-medium">
                  Size ({units.base.symbol})
                </th>
                <th className="pb-1 text-right font-medium">Time</th>
              </tr>
            </thead>
            <tbody>
              {trades.map((t) => (
                <tr key={t.cursor}>
                  <td className="py-0.5">
                    <Price text={units.price(t.price)} side={t.takerSide} />
                  </td>
                  <td className="py-0.5 text-right tabular-nums">
                    {units.size(t.size)}
                  </td>
                  <td className="py-0.5 text-right text-muted-foreground tabular-nums">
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
