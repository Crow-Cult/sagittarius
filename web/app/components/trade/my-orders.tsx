"use client"

import type { MarketUnits } from "@sagittarius/sdk"

import { Button } from "@/components/ui/button"
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card"
import { useOpenOrders } from "@/lib/account"
import { receiptText } from "@/lib/reasons"
import { useWallet } from "@/lib/wallet"

import { Price } from "../market/price"
import { Stamp } from "../market/stamp"

const STATE_TEXT = {
  queued: "waiting for a nonce",
  sending: "sending",
  admitted: "in the mempool",
  retrying: "resending",
  done: "",
  failed: "failed",
  lost: "lost",
} as const

export function MyOrders({
  market,
  units,
}: {
  market: number
  units: MarketUnits
}) {
  const wallet = useWallet()
  const orders = useOpenOrders(wallet.account)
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
            <h3 className="mb-1 text-xs font-medium text-muted-foreground">
              Sent from this browser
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
