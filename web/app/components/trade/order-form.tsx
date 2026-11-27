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
import { topOfBook } from "@/lib/market-data"
import {
  DEFAULT_SLIPPAGE_BPS,
  SHARES,
  lotsForShare,
  marketPrice,
  parseSlippage,
} from "@/lib/orders"
import { useBook } from "@/lib/queries"
import { useTrust } from "@/lib/trust"
import { PAUSED } from "@/lib/verification"
import { useWallet } from "@/lib/wallet"

const TIFS: { value: TimeInForce; label: string }[] = [
  { value: "gtc", label: "Good till cancelled" },
  { value: "ioc", label: "Immediate or cancel" },
  { value: "post-only", label: "Post only" },
]

/** W3 (D-208): a limit order at its price, or a market order: immediate or
 * cancel at the worst price the slippage bound accepts. */
type Kind = "limit" | "market"

function parse(
  units: MarketUnits,
  price: string | bigint,
  size: string
): { price: bigint; size: bigint } | { error: string } {
  try {
    const p = typeof price === "bigint" ? price : units.parsePrice(price)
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
  const book = useBook(market, 1)
  const [side, setSide] = useState<Side>("bid")
  const [kind, setKind] = useState<Kind>("limit")
  const [tif, setTif] = useState<TimeInForce>("gtc")
  const [price, setPrice] = useState("")
  const [slippage, setSlippage] = useState(String(DEFAULT_SLIPPAGE_BPS / 100))
  const [size, setSize] = useState(units.size(minLots))

  if (wallet.blocked !== null && wallet.blocked !== "Loading") {
    return (
      <Card className="h-full min-h-0 gap-2 overflow-hidden">
        <CardHeader className="shrink-0">
          <CardTitle>Trade</CardTitle>
        </CardHeader>
        <CardContent className="min-h-0 flex-1 overflow-y-auto text-sm">
          {wallet.mode === "key" ? (
            <>
              <Link href="/account" className="underline">
                Connect a wallet, or create or import a key
              </Link>{" "}
              to trade.
            </>
          ) : (
            <>
              {wallet.blocked}.{" "}
              <Link href="/account" className="underline">
                Go to the account page
              </Link>
            </>
          )}
        </CardContent>
      </Card>
    )
  }

  // A market order's price: the worst the bound accepts (D-208).
  const top = book.data ? topOfBook(book.data) : undefined
  const best = side === "bid" ? top?.ask : top?.bid
  const slippageBps = parseSlippage(slippage)
  const worst =
    slippageBps === undefined ? undefined : marketPrice(side, best, slippageBps)
  const marketError =
    slippageBps === undefined
      ? "Enter a slippage bound from 0.01% to 50%"
      : worst === undefined
        ? side === "bid"
          ? "There are no asks to buy from"
          : "There are no bids to sell to"
        : undefined
  const parsed =
    kind === "market"
      ? marketError !== undefined
        ? { error: marketError }
        : parse(units, worst as bigint, size)
      : price === ""
        ? undefined
        : parse(units, price, size)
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
      {
        kind: "place",
        market,
        side,
        price: ok.price,
        size: ok.size,
        tif: kind === "market" ? "ioc" : tif,
      },
    ])
  }
  // W3: size from a share of the balance, at the price the order would lock.
  const sizingPrice =
    kind === "market"
      ? worst
      : (() => {
          try {
            return price === "" ? undefined : units.parsePrice(price)
          } catch {
            return undefined
          }
        })()
  const sizeFrom = (share: number) => {
    if (available === undefined) return
    setSize(
      units.size(lotsForShare(units, side, available, share, sizingPrice))
    )
  }

  return (
    <Card className="h-full min-h-0 gap-2 overflow-hidden">
      <CardHeader className="shrink-0">
        <div className="flex w-full min-w-0 flex-col gap-1">
          <CardTitle>Trade</CardTitle>
          <span className="text-xs text-muted-foreground tabular-nums">
            Available{" "}
            {available === undefined
              ? "–"
              : side === "bid"
                ? `${formatRatio(available, quoteScale, units.quote.decimals)} ${units.quote.symbol}`
                : `${formatRatio(available, 10n ** BigInt(units.base.decimals), units.base.decimals)} ${units.base.symbol}`}
          </span>
        </div>
      </CardHeader>
      <CardContent className="min-h-0 flex-1 overflow-y-auto">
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
          <div
            className="grid grid-cols-2 gap-1"
            role="group"
            aria-label="Order type"
          >
            {(["limit", "market"] as const).map((k) => (
              <Button
                key={k}
                type="button"
                size="sm"
                variant={kind === k ? "secondary" : "ghost"}
                aria-pressed={kind === k}
                onClick={() => setKind(k)}
              >
                {k === "limit" ? "Limit" : "Market"}
              </Button>
            ))}
          </div>
          {kind === "limit" ? (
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
          ) : (
            <div className="grid gap-1.5">
              <Label htmlFor="slippage">Slippage bound (%)</Label>
              <Input
                id="slippage"
                inputMode="decimal"
                value={slippage}
                aria-invalid={slippageBps === undefined ? true : undefined}
                aria-describedby="market-note"
                onChange={(e) => setSlippage(e.target.value)}
              />
              <p id="market-note" className="text-xs text-muted-foreground">
                Fills at the best prices up to the worst price below; whatever
                cannot fill there is cancelled.
              </p>
            </div>
          )}
          <div className="grid gap-1.5">
            <Label htmlFor="size">Size ({units.base.symbol})</Label>
            <Input
              id="size"
              inputMode="decimal"
              value={size}
              aria-invalid={parsed && "error" in parsed ? true : undefined}
              onChange={(e) => setSize(e.target.value)}
            />
            <div
              className="grid grid-cols-4 gap-1"
              role="group"
              aria-label="Size from balance"
            >
              {SHARES.map((share) => (
                <Button
                  key={share}
                  type="button"
                  size="xs"
                  variant="outline"
                  disabled={
                    available === undefined ||
                    (side === "bid" && sizingPrice === undefined)
                  }
                  onClick={() => sizeFrom(share)}
                >
                  {share / 100}%
                </Button>
              ))}
            </div>
          </div>
          {kind === "limit" ? (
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
          ) : null}
          <dl className="space-y-1 text-xs text-muted-foreground tabular-nums">
            {kind === "market" ? (
              <div className="flex justify-between">
                <dt>Worst price</dt>
                <dd>
                  {worst === undefined
                    ? "–"
                    : `${units.price(worst)} ${units.quote.symbol}`}
                </dd>
              </div>
            ) : null}
            <div className="flex justify-between">
              <dt>{kind === "market" ? "At most" : "Total"}</dt>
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
              wallet.blocked !== null ||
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
