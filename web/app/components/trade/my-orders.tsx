"use client"

import type { MarketUnits } from "@sagittarius/sdk"

import { Button } from "@/components/ui/button"
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card"
import type { RestingOrder } from "@sagittarius/sdk"

import { useOpenOrders } from "@/lib/account"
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

/** D-199: whether the light client proved this order as listed. */
function OrderMark({ order }: { order: RestingOrder }) {
  return <VerifiedMark mark={useOrderMark(order)} />
}

export function MyOrders({
  market,
  units,
}: {
  market: number
  units: MarketUnits
}) {
  const wallet = useWallet()
  const trust = useTrust()
  const orders = useOpenOrders(wallet.account, ORDERS_SHOWN)
  if (!wallet.account) return null
  const mine = orders.data?.orders.filter((o) => o.market === market) ?? []
  const recent = wallet.entries.slice(0, 8)
  return (
    <Card>
      <CardHeader>
        <CardTitle>Your orders</CardTitle>
        <Stamp stamp={orders.data} />
      </CardHeader>
      <CardContent className="space-y-4">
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
                <th className="pb-1 text-right font-medium">Remaining</th>
                <th className="pb-1" />
              </tr>
            </thead>
            <tbody>
              {mine.map((o) => (
                <tr
                  key={`${o.order.height}.${o.order.txIndex}.${o.order.actionIndex}`}
                >
                  <td className="py-0.5">
                    <OrderMark order={o} />
                  </td>
                  <td className="py-0.5">
                    {o.side === "bid" ? "Buy" : "Sell"}
                  </td>
                  <td className="py-0.5 text-right">
                    <Price text={units.price(o.price)} side={o.side} />
                  </td>
                  <td className="py-0.5 text-right tabular-nums">
                    {units.size(o.remaining)}
                  </td>
                  <td className="py-0.5 text-right">
                    <Button
                      size="xs"
                      variant="ghost"
                      disabled={trust.paused}
                      title={trust.paused ? "Signing is paused" : undefined}
                      onClick={() =>
                        wallet.submit([
                          { kind: "cancel", market, order: o.order },
                        ])
                      }
                    >
                      Cancel
                    </Button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
        {orders.data?.next ? (
          <p className="text-xs text-muted-foreground">
            Showing your 50 oldest open orders across markets.
          </p>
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
