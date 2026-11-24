"use client"

import type { Trade } from "@sagittarius/sdk"

import { useFirstMarket, useLatestTrades, useNetwork } from "./data"

const clock = new Intl.DateTimeFormat(undefined, {
  hour: "2-digit",
  minute: "2-digit",
  second: "2-digit",
})

/** Buyer-initiated green, seller-initiated red, as in the app. */
function sideClass(side: Trade["takerSide"]): string {
  return side === "bid"
    ? "text-emerald-700 dark:text-emerald-400"
    : "text-red-700 dark:text-red-400"
}

function Figure({
  label,
  value,
  note,
}: {
  label: string
  value: string
  note?: string
}) {
  return (
    <div className="space-y-1">
      <dt className="text-xs text-muted-foreground">{label}</dt>
      <dd className="font-mono text-2xl tracking-tight tabular-nums">
        {value}
      </dd>
      {note ? <dd className="text-xs text-muted-foreground">{note}</dd> : null}
    </div>
  )
}

/**
 * The devnet, live: how far it has finalized and certified, its epoch and
 * the market's latest trades. Polled once a second; says so plainly when
 * the network does not answer.
 */
export function LiveStrip() {
  const network = useNetwork()
  const market = useFirstMarket()
  const trades = useLatestTrades(market.data?.id)
  const status = network.data
  const units = market.data?.units
  const last = trades.data?.[0]
  const behind =
    status && status.committed > status.certified
      ? status.committed - status.certified
      : 0n

  return (
    <section
      aria-labelledby="live-title"
      className="rounded-2xl border bg-card p-6 text-card-foreground sm:p-8"
    >
      <div className="mb-6 flex items-center gap-3">
        <span
          aria-hidden="true"
          className={
            network.isError
              ? "size-2 rounded-full bg-muted-foreground"
              : "size-2 rounded-full bg-primary motion-safe:animate-pulse"
          }
        />
        <h2 id="live-title" className="text-sm font-medium">
          The Sagittarius devnet, live
        </h2>
      </div>

      {network.isError ? (
        <p role="status" className="text-sm text-muted-foreground">
          The devnet is not answering right now. These figures return when it
          does; nothing you hold depends on this page.
        </p>
      ) : (
        <div className="grid gap-8 lg:grid-cols-[1fr_20rem]">
          <dl className="grid grid-cols-2 gap-6 sm:grid-cols-4">
            <Figure
              label="Finalized height"
              value={status ? status.committed.toLocaleString() : "–"}
            />
            <Figure
              label="Certified by validators"
              value={status ? status.certified.toLocaleString() : "–"}
              note={
                status
                  ? behind > 0n
                    ? `${behind} heights to go`
                    : "up to date"
                  : undefined
              }
            />
            <Figure
              label="Epoch"
              value={status ? status.epoch.toLocaleString() : "–"}
            />
            <Figure
              label={market.data ? `Last ${market.data.name}` : "Last price"}
              value={last && units ? units.price(last.price) : "–"}
              note={trades.data && !last ? "no trades yet" : undefined}
            />
          </dl>

          <div>
            <h3 className="mb-2 text-xs text-muted-foreground">
              Latest trades
            </h3>
            {trades.data && trades.data.length > 0 && units ? (
              <ol
                aria-label="Latest trades"
                className="space-y-1 font-mono text-sm tabular-nums"
              >
                {trades.data.map((t) => (
                  <li
                    key={t.cursor}
                    className="flex justify-between gap-3 duration-500 motion-safe:animate-in motion-safe:fade-in motion-safe:slide-in-from-top-1"
                  >
                    <span className={sideClass(t.takerSide)}>
                      {t.takerSide === "bid" ? "Buy" : "Sell"}{" "}
                      {units.price(t.price)}
                    </span>
                    <span className="text-muted-foreground">
                      {units.size(t.size)}
                    </span>
                    <span className="text-muted-foreground">
                      {t.time === null ? "" : clock.format(Number(t.time))}
                    </span>
                  </li>
                ))}
              </ol>
            ) : (
              <p className="text-sm text-muted-foreground">
                {trades.data ? "No trades yet." : "Loading…"}
              </p>
            )}
          </div>
        </div>
      )}
    </section>
  )
}
