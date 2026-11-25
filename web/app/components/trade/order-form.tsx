"use client"

import {
  type MarketUnits,
  type Side,
  type TimeInForce,
  UnitError,
  formatRatio,
} from "@sagittarius/sdk"
import Link from "next/link"
import { useState } from "react"

import { Button } from "@/components/ui/button"
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card"
import { Input } from "@/components/ui/input"
import { Label } from "@/components/ui/label"
import { useAccount } from "@/lib/account"
import { useTrust } from "@/lib/trust"
import { PAUSED } from "@/lib/verification"
import { useWallet } from "@/lib/wallet"

const TIFS: { value: TimeInForce; label: string }[] = [
  { value: "gtc", label: "Good till cancelled" },
  { value: "ioc", label: "Immediate or cancel" },
  { value: "post-only", label: "Post only" },
]

function parse(
  units: MarketUnits,
  price: string,
  size: string
): { price: bigint; size: bigint } | { error: string } {
  try {
    const p = units.parsePrice(price)
    const s = units.parseSize(size)
    if (p === 0n) return { error: "Enter a price above zero" }
    if (s === 0n) return { error: "Enter a size above zero" }
    return { price: p, size: s }
  } catch (error) {
    // "a price is a multiple of 0.01" → "A price is a multiple of 0.01"
    const text = error instanceof UnitError ? error.message : String(error)
    return { error: text.charAt(0).toUpperCase() + text.slice(1) }
  }
}

export function OrderForm({
  market,
  units,
  minLots,
  takerFeeBps,
}: {
  market: number
  units: MarketUnits
  minLots: bigint
  takerFeeBps: number
}) {
  const wallet = useWallet()
  const trust = useTrust()
  const info = useAccount(wallet.account)
  const [side, setSide] = useState<Side>("bid")
  const [tif, setTif] = useState<TimeInForce>("gtc")
  const [price, setPrice] = useState("")
  const [size, setSize] = useState(units.size(minLots))

  if (wallet.account === null) {
    return (
      <Card>
        <CardHeader>
          <CardTitle>Trade</CardTitle>
        </CardHeader>
        <CardContent className="text-sm">
          <Link href="/account" className="underline">
            Create or import a key
          </Link>{" "}
          to trade.
        </CardContent>
      </Card>
    )
  }

  const parsed = price === "" ? undefined : parse(units, price, size)
  const ok = parsed && "price" in parsed ? parsed : undefined
  // Quote for the whole order: price · lots · tick value, in quote units.
  const quoteUnits = ok ? ok.price * ok.size * units.tickValue : undefined
  const feeUnits =
    quoteUnits !== undefined
      ? (quoteUnits * BigInt(takerFeeBps) + 9_999n) / 10_000n
      : undefined
  const quoteScale = 10n ** BigInt(units.quote.decimals)
  const available = info.data?.balances.find(
    (b) => b.asset === (side === "bid" ? units.quote.id : units.base.id)
  )?.available
  const tooSmall = ok && ok.size < minLots

  const place = () => {
    if (!ok || tooSmall || trust.paused) return
    wallet.submit([
      { kind: "place", market, side, price: ok.price, size: ok.size, tif },
    ])
  }

  return (
    <Card>
      <CardHeader>
        <CardTitle>Trade</CardTitle>
        <span className="text-xs text-muted-foreground tabular-nums">
          Available{" "}
          {available === undefined
            ? "–"
            : side === "bid"
              ? `${formatRatio(available, quoteScale, units.quote.decimals)} ${units.quote.symbol}`
              : `${formatRatio(available, 10n ** BigInt(units.base.decimals), units.base.decimals)} ${units.base.symbol}`}
        </span>
      </CardHeader>
      <CardContent>
        <form
          className="space-y-3"
          onSubmit={(e) => {
            e.preventDefault()
            place()
          }}
        >
          <div
            className="grid grid-cols-2 gap-1"
            role="group"
            aria-label="Side"
          >
            <Button
              type="button"
              variant={side === "bid" ? "default" : "outline"}
              aria-pressed={side === "bid"}
              onClick={() => setSide("bid")}
            >
              Buy {units.base.symbol}
            </Button>
            <Button
              type="button"
              variant={side === "ask" ? "destructive" : "outline"}
              aria-pressed={side === "ask"}
              onClick={() => setSide("ask")}
            >
              Sell {units.base.symbol}
            </Button>
          </div>
          <div className="grid gap-1.5">
            <Label htmlFor="price">Price ({units.quote.symbol})</Label>
            <Input
              id="price"
              inputMode="decimal"
              placeholder={formatRatio(0n, 1n, units.priceDecimals)}
              value={price}
              aria-invalid={parsed && "error" in parsed ? true : undefined}
              onChange={(e) => setPrice(e.target.value)}
            />
          </div>
          <div className="grid gap-1.5">
            <Label htmlFor="size">Size ({units.base.symbol})</Label>
            <Input
              id="size"
              inputMode="decimal"
              value={size}
              aria-invalid={parsed && "error" in parsed ? true : undefined}
              onChange={(e) => setSize(e.target.value)}
            />
          </div>
          <div className="grid gap-1.5">
            <Label htmlFor="tif">Time in force</Label>
            <select
              id="tif"
              className="h-8 rounded-lg border border-input bg-transparent px-2 text-sm dark:bg-input/30"
              value={tif}
              onChange={(e) => setTif(e.target.value as TimeInForce)}
            >
              {TIFS.map((t) => (
                <option key={t.value} value={t.value}>
                  {t.label}
                </option>
              ))}
            </select>
          </div>
          <dl className="space-y-1 text-xs text-muted-foreground tabular-nums">
            <div className="flex justify-between">
              <dt>Total</dt>
              <dd>
                {quoteUnits === undefined
                  ? "–"
                  : `${formatRatio(quoteUnits, quoteScale, units.quote.decimals)} ${units.quote.symbol}`}
              </dd>
            </div>
            <div className="flex justify-between">
              <dt>Fee if it takes ({takerFeeBps / 100}%)</dt>
              <dd>
                {feeUnits === undefined
                  ? "–"
                  : `${formatRatio(feeUnits, quoteScale, units.quote.decimals)} ${units.quote.symbol}`}
              </dd>
            </div>
          </dl>
          {parsed && "error" in parsed ? (
            <p role="alert" className="text-xs text-destructive">
              {parsed.error}.
            </p>
          ) : tooSmall ? (
            <p role="alert" className="text-xs text-destructive">
              The smallest order is {units.size(minLots)} {units.base.symbol}.
            </p>
          ) : null}
          <Button
            type="submit"
            className="w-full"
            disabled={
              !ok ||
              Boolean(tooSmall) ||
              !wallet.context ||
              !wallet.account ||
              trust.paused
            }
          >
            {side === "bid" ? "Buy" : "Sell"} {units.base.symbol}
          </Button>
          {trust.paused ? (
            <p role="alert" className="text-xs text-destructive">
              {PAUSED}
            </p>
          ) : null}
          {wallet.contextError ? (
            <p role="alert" className="text-xs text-destructive">
              Cannot sign: {wallet.contextError.message}
            </p>
          ) : null}
        </form>
      </CardContent>
    </Card>
  )
}
