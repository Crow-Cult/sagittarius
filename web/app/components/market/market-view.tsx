"use client"

import Link from "next/link"

import { Skeleton } from "@/components/ui/skeleton"
import { topOfBook } from "@/lib/market-data"
import { useBook, useMarket, useTape } from "@/lib/queries"

import { MyOrders } from "../trade/my-orders"
import { OrderForm } from "../trade/order-form"
import { DepthLadder } from "./depth-ladder"
import { NodeError } from "./node-error"
import { Price } from "./price"
import { PriceChart } from "./price-chart"
import { TradeTape } from "./trade-tape"

export function MarketView({ id }: { id: number }) {
  const { market, isPending, error } = useMarket(id)
  const book = useBook(id, 1)
  const tape = useTape(id)
  if (isPending) return <Skeleton className="h-[32rem] w-full" />
  if (!market) {
    return (
      <div className="space-y-3">
        <NodeError error={error} />
        {!error ? <p>There is no market {id}.</p> : null}
        <Link className="text-sm underline" href="/markets">
          All markets
        </Link>
      </div>
    )
  }
  const { units } = market
  const top = book.data ? topOfBook(book.data) : undefined
  const last = tape.data?.trades.find((t) => t.size > 0n)
  return (
    <div className="space-y-4">
      <NodeError error={book.error ?? tape.error} />
      <header className="flex flex-wrap items-baseline gap-x-6 gap-y-1">
        <h1 className="text-xl font-medium">
          {units.base.symbol}/{units.quote.symbol}
        </h1>
        <span className="text-lg">
          {last ? (
            <Price text={units.price(last.price)} side={last.takerSide} />
          ) : (
            "–"
          )}
        </span>
        <dl className="flex gap-4 text-xs text-muted-foreground">
          <div>
            <dt className="inline">Bid </dt>
            <dd className="inline tabular-nums">
              {top?.bid !== undefined ? units.price(top.bid) : "–"}
            </dd>
          </div>
          <div>
            <dt className="inline">Ask </dt>
            <dd className="inline tabular-nums">
              {top?.ask !== undefined ? units.price(top.ask) : "–"}
            </dd>
          </div>
          <div>
            <dt className="inline">Lot </dt>
            <dd className="inline tabular-nums">
              {units.size(1n)} {units.base.symbol}
            </dd>
          </div>
          <div>
            <dt className="inline">Fees </dt>
            <dd className="inline tabular-nums">
              {market.market.makerFeeBps / 100}% /{" "}
              {market.market.takerFeeBps / 100}%
            </dd>
          </div>
        </dl>
      </header>
      <div className="grid gap-4 lg:grid-cols-[1fr_20rem_18rem]">
        <PriceChart market={id} units={units} />
        <DepthLadder market={id} units={units} />
        <TradeTape market={id} units={units} />
      </div>
      <div className="grid gap-4 lg:grid-cols-[22rem_1fr]">
        <OrderForm
          market={id}
          units={units}
          minLots={market.market.minLots}
          takerFeeBps={market.market.takerFeeBps}
        />
        <MyOrders market={id} units={units} />
      </div>
    </div>
  )
}
