"use client"

import type { Market, MarketUnits } from "@sagittarius/sdk"
import { marketUnits } from "@sagittarius/sdk"
import { useQuery } from "@tanstack/react-query"
import Link from "next/link"

import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card"
import { Skeleton } from "@/components/ui/skeleton"
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table"
import { polled, topOfBook } from "@/lib/market-data"
import { node, useBook, useMarkets } from "@/lib/queries"

import { NodeError } from "./node-error"
import { Price } from "./price"
import { Stamp } from "./stamp"

function Row({ market, units }: { market: Market; units: MarketUnits }) {
  const book = useBook(market.id, 1)
  const last = useQuery({
    queryKey: ["last", market.id],
    queryFn: () => node.trades(market.id, { limit: 1 }),
    ...polled,
  })
  const top = book.data ? topOfBook(book.data) : undefined
  const fill = last.data?.trades.at(-1)
  const dash = <span className="text-muted-foreground">–</span>
  return (
    <TableRow>
      <TableCell>
        <Link
          href={`/markets/${market.id}`}
          className="font-medium underline-offset-4 hover:underline"
        >
          {units.base.symbol}/{units.quote.symbol}
        </Link>
      </TableCell>
      <TableCell className="text-right">
        {fill ? (
          <Price text={units.price(fill.price)} side={fill.takerSide} />
        ) : (
          dash
        )}
      </TableCell>
      <TableCell className="text-right tabular-nums">
        {top?.bid !== undefined ? units.price(top.bid) : dash}
      </TableCell>
      <TableCell className="text-right tabular-nums">
        {top?.ask !== undefined ? units.price(top.ask) : dash}
      </TableCell>
      <TableCell className="text-right tabular-nums">
        {top?.spread !== undefined ? units.price(top.spread) : dash}
      </TableCell>
      <TableCell className="text-right tabular-nums">
        {units.size(1n)} {units.base.symbol}
      </TableCell>
      <TableCell className="text-right tabular-nums">
        {market.makerFeeBps / 100}% / {market.takerFeeBps / 100}%
      </TableCell>
    </TableRow>
  )
}

export function MarketsTable() {
  const markets = useMarkets()
  const data = markets.data
  return (
    <Card>
      <CardHeader>
        <CardTitle>Markets</CardTitle>
        <Stamp stamp={data} />
      </CardHeader>
      <CardContent className="space-y-3">
        <NodeError error={markets.error} />
        {!data ? (
          <Skeleton className="h-24 w-full" />
        ) : (
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>Market</TableHead>
                <TableHead className="text-right">Last</TableHead>
                <TableHead className="text-right">Bid</TableHead>
                <TableHead className="text-right">Ask</TableHead>
                <TableHead className="text-right">Spread</TableHead>
                <TableHead className="text-right">Lot</TableHead>
                <TableHead className="text-right">Maker / taker</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {data.markets.map((m) => (
                <Row
                  key={m.id}
                  market={m}
                  units={marketUnits(m, data.assets)}
                />
              ))}
            </TableBody>
          </Table>
        )}
      </CardContent>
    </Card>
  )
}
