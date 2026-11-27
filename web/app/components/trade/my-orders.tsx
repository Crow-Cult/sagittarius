"use client"

import {
  type MarketUnits,
  type RestingOrder,
  formatAmount,
} from "@sagittarius/sdk"
import { useState } from "react"

import { Button } from "@/components/ui/button"
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card"
import { useAccountFills, useOpenOrders, FILLS_HELD } from "@/lib/account"
import {
  type ClosedOrder,
  type OrderFills,
  type Progress,
  closedOrders,
  fillsByOrder,
  orderKey,
  progress,
} from "@/lib/orders"
import { receiptText } from "@/lib/reasons"
import { useTrust } from "@/lib/trust"
import { ORDERS_SHOWN, useOrderMark } from "@/lib/verifier"
import { useWallet } from "@/lib/wallet"

import { Price } from "../market/price"
import { Stamp } from "../market/stamp"
import { NodesWord, VerifiedMark } from "../verify/verified-mark"

const STATE_TEXT = {
  queued: "waiting for a nonce",
  sending: "sending",
  admitted: "in the mempool",
  retrying: "resending",
  done: "",
  failed: "failed",
  lost: "lost",
} as const

/** Closed orders listed at most. */
const HISTORY_SHOWN = 20

/** D-199: whether the light client proved this order as listed. */
function OrderMark({ order }: { order: RestingOrder }) {
  return <VerifiedMark mark={useOrderMark(order)} />
}

/** W3: "filled / original", a lower bound when the fills held are cut. */
function filledText(units: MarketUnits, p: Progress): string {
  const at = p.atLeast ? "≥ " : ""
  return `${at}${units.size(p.filled)} / ${at}${units.size(p.original)}`
}

function FillBar({ p }: { p: Progress }) {
  const percent = p.original === 0n ? 0 : Number((p.filled * 100n) / p.original)
  return (
    <span
      role="progressbar"
      aria-label="Filled"
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={percent}
      className="ml-auto block h-1 w-16 overflow-hidden rounded-full bg-muted"
    >
      <span
        className="block h-full bg-primary"
        style={{ width: `${percent}%` }}
      />
    </span>
  )
}

/** W3: the fills of one of the trader's orders, oldest first. */
function FillsTable({
  units,
  order,
  fills,
}: {
  units: MarketUnits
  order: RestingOrder | ClosedOrder
  fills: OrderFills
}) {
  // Fees are paid in the asset received (D-115).
  const asset = order.side === "ask" ? units.quote : units.base
  return (
    <table
      className="w-full text-xs"
      aria-label={`Fills of order ${order.order.height}.${order.order.txIndex}.${order.order.actionIndex}`}
    >
      <thead>
        <tr className="text-muted-foreground">
          <th className="text-left font-medium">Time (UTC)</th>
          <th className="text-right font-medium">Price</th>
          <th className="text-right font-medium">Size</th>
          <th className="text-right font-medium">Fee</th>
          <th className="text-right font-medium">As</th>
        </tr>
      </thead>
      <tbody>
        {fills.fills.map((f) => (
          <tr key={f.trade.cursor}>
            <td className="tabular-nums">
              {f.trade.time === null
                ? "–"
                : new Date(Number(f.trade.time)).toISOString().slice(11, 19)}
            </td>
            <td className="text-right tabular-nums">
              {units.price(f.trade.price)}
            </td>
            <td className="text-right tabular-nums">
              {units.size(f.trade.size)}
            </td>
            <td className="text-right tabular-nums">
              {formatAmount(f.fee, asset)} {asset.symbol}
            </td>
            <td className="text-right">{f.asMaker ? "maker" : "taker"}</td>
          </tr>
        ))}
      </tbody>
    </table>
  )
}

function OpenOrderRow({
  units,
  market,
  order,
  fills,
  historyCut,
}: {
  units: MarketUnits
  market: number
  order: RestingOrder
  fills: OrderFills | undefined
  historyCut: boolean
}) {
  const wallet = useWallet()
  const trust = useTrust()
  const [open, setOpen] = useState(false)
  const p = progress(order, fills, historyCut)
  const count = fills?.fills.length ?? 0
  return (
    <>
      <tr>
        <td className="py-0.5">
          <OrderMark order={order} />
        </td>
        <td className="py-0.5">{order.side === "bid" ? "Buy" : "Sell"}</td>
        <td className="py-0.5 text-right">
          <Price text={units.price(order.price)} side={order.side} />
        </td>
        <td className="py-0.5 text-right tabular-nums">
          {filledText(units, p)}
          <FillBar p={p} />
        </td>
        <td className="py-0.5 text-right tabular-nums">
          {units.size(order.remaining)}
        </td>
        <td className="py-0.5 text-right">{p.status}</td>
        <td className="py-0.5 text-right whitespace-nowrap">
          {count > 0 ? (
            <Button
              size="xs"
              variant="ghost"
              aria-expanded={open}
              onClick={() => setOpen(!open)}
            >
              Fills ({count})
            </Button>
          ) : null}
          <Button
            size="xs"
            variant="ghost"
            disabled={trust.paused}
            title={trust.paused ? "Signing is paused" : undefined}
            onClick={() =>
              wallet.submit([{ kind: "cancel", market, order: order.order }])
            }
          >
            {p.status === "partially filled" ? "Cancel rest" : "Cancel"}
          </Button>
        </td>
      </tr>
      {open && fills ? (
        <tr>
          <td />
          <td colSpan={6} className="pb-2">
            <FillsTable units={units} order={order} fills={fills} />
          </td>
        </tr>
      ) : null}
    </>
  )
}

function HistoryRow({
  units,
  order,
  fills,
}: {
  units: MarketUnits
  order: ClosedOrder
  fills: OrderFills | undefined
}) {
  const [open, setOpen] = useState(false)
  const count = fills?.fills.length ?? 0
  return (
    <>
      <tr>
        <td className="py-0.5">
          {order.side === undefined
            ? "–"
            : order.side === "bid"
              ? "Buy"
              : "Sell"}
        </td>
        <td className="py-0.5 text-right">
          {order.price === undefined || order.side === undefined ? (
            "–"
          ) : (
            <Price text={units.price(order.price)} side={order.side} />
          )}
        </td>
        <td className="py-0.5 text-right tabular-nums">
          {order.original === undefined
            ? units.size(order.filled)
            : `${units.size(order.filled)} / ${units.size(order.original)}`}
        </td>
        <td className="py-0.5 text-right">{order.status}</td>
        <td className="py-0.5 text-right">
          {count > 0 ? (
            <Button
              size="xs"
              variant="ghost"
              aria-expanded={open}
              onClick={() => setOpen(!open)}
            >
              Fills ({count})
            </Button>
          ) : null}
        </td>
      </tr>
      {open && fills ? (
        <tr>
          <td colSpan={5} className="pb-2">
            <FillsTable units={units} order={order} fills={fills} />
          </td>
        </tr>
      ) : null}
    </>
  )
}

export function MyOrders({
  market,
  units,
}: {
  market: number
  units: MarketUnits
}) {
  const wallet = useWallet()
  const orders = useOpenOrders(wallet.account, ORDERS_SHOWN)
  const trades = useAccountFills(wallet.account)
  if (!wallet.account) return null
  const all = orders.data?.orders ?? []
  const mine = all.filter((o) => o.market === market)
  const recent = wallet.entries.slice(0, 8)
  const fills = fillsByOrder(trades.data?.trades ?? [], wallet.account)
  // The fills held may not reach an order's first fill (D-133).
  const historyCut =
    Boolean(trades.data?.truncated) ||
    (trades.data?.trades.length ?? 0) >= FILLS_HELD
  // Only when the whole list is held can an order missing from it be closed.
  const closed = orders.data?.next
    ? []
    : closedOrders(
        market,
        wallet.entries,
        new Set(all.map((o) => orderKey(o.market, o.order))),
        fills
      ).slice(0, HISTORY_SHOWN)
  return (
    <Card className="max-h-44 min-h-0 shrink-0 gap-2 overflow-hidden">
      <CardHeader className="shrink-0">
        <CardTitle>Your orders</CardTitle>
        <Stamp stamp={orders.data} />
      </CardHeader>
      <CardContent className="min-h-0 space-y-4 overflow-y-auto">
        {mine.length === 0 ? (
          <p className="text-sm text-muted-foreground">
            No open orders in this market.
          </p>
        ) : (
          <table className="w-full text-xs" aria-label="Open orders">
            <thead>
              <tr className="text-muted-foreground">
                <th className="w-5 pb-1">
                  <span className="sr-only">Verified</span>
                </th>
                <th className="pb-1 text-left font-medium">Side</th>
                <th className="pb-1 text-right font-medium">Price</th>
                <th className="pb-1 text-right font-medium">Filled</th>
                <th className="pb-1 text-right font-medium">Remaining</th>
                <th className="pb-1 text-right font-medium">Status</th>
                <th className="pb-1">
                  <span className="sr-only">Actions</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {mine.map((o) => (
                <OpenOrderRow
                  key={orderKey(o.market, o.order)}
                  units={units}
                  market={market}
                  order={o}
                  fills={fills.get(orderKey(o.market, o.order))}
                  historyCut={historyCut}
                />
              ))}
            </tbody>
          </table>
        )}
        {orders.data?.next ? (
          <p className="text-xs text-muted-foreground">
            Showing your 50 oldest open orders across markets.
          </p>
        ) : null}
        {closed.length > 0 ? (
          <div>
            <h3 className="mb-1 flex items-baseline justify-between gap-2 text-xs font-medium text-muted-foreground">
              <span>Order history</span>
              <NodesWord />
            </h3>
            <table className="w-full text-xs" aria-label="Order history">
              <thead>
                <tr className="text-muted-foreground">
                  <th className="pb-1 text-left font-medium">Side</th>
                  <th className="pb-1 text-right font-medium">Price</th>
                  <th className="pb-1 text-right font-medium">Filled</th>
                  <th className="pb-1 text-right font-medium">Status</th>
                  <th className="pb-1">
                    <span className="sr-only">Fills</span>
                  </th>
                </tr>
              </thead>
              <tbody>
                {closed.map((c) => (
                  <HistoryRow
                    key={c.key}
                    units={units}
                    order={c}
                    fills={fills.get(c.key)}
                  />
                ))}
              </tbody>
            </table>
          </div>
        ) : null}
        {recent.length > 0 ? (
          <div>
            <h3 className="mb-1 flex items-baseline justify-between gap-2 text-xs font-medium text-muted-foreground">
              <span>Sent from this browser</span>
              <NodesWord />
            </h3>
            <ul className="space-y-1 text-xs" aria-live="polite">
              {recent.map((e) => {
                const a = e.payload[0]
                const what =
                  e.fills !== undefined
                    ? `Empty transaction for nonce ${e.nonce}`
                    : a?.kind === "place"
                      ? `${a.side === "bid" ? "Buy" : "Sell"} ${units.size(a.size)} at ${units.price(a.price)} (${a.tif})`
                      : a?.kind === "cancel"
                        ? `Cancel order ${a.order.height}.${a.order.txIndex}.${a.order.actionIndex}`
                        : (a?.kind ?? "")
                // A filler says whether it took the nonce; a lost order
                // settled by one has no receipt and says what became of it.
                const outcome =
                  e.fills !== undefined
                    ? (e.error ??
                      (e.state === "done"
                        ? "took the nonce"
                        : STATE_TEXT[e.state]))
                    : e.receipt
                      ? receiptText(e.receipt)
                      : (e.error ?? STATE_TEXT[e.state])
                return (
                  <li key={e.id} className="flex justify-between gap-2">
                    <span className="truncate">{what}</span>
                    <span
                      className={
                        e.state === "failed" ||
                        e.state === "lost" ||
                        outcome.startsWith("rejected")
                          ? "text-destructive"
                          : "text-muted-foreground"
                      }
                    >
                      {outcome || STATE_TEXT[e.state]}
                    </span>
                  </li>
                )
              })}
            </ul>
          </div>
        ) : null}
      </CardContent>
    </Card>
  )
}
