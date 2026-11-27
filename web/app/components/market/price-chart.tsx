"use client"

import type { MarketUnits } from "@sagittarius/sdk"
import {
  CandlestickSeries,
  ColorType,
  type IChartApi,
  type ISeriesApi,
  type UTCTimestamp,
  createChart,
} from "lightweight-charts"
import { useTheme } from "next-themes"
import { useEffect, useMemo, useRef, useState } from "react"

import { Button } from "@/components/ui/button"
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card"
import { candles } from "@/lib/market-data"
import { useTape } from "@/lib/queries"

const INTERVALS = [
  { label: "10s", seconds: 10 },
  { label: "1m", seconds: 60 },
  { label: "5m", seconds: 300 },
] as const

// The chart's own axis is in UTC; the tape shows local time, so the chart
// formats its times the same way.
const localTime = new Intl.DateTimeFormat(undefined, {
  hour: "2-digit",
  minute: "2-digit",
  second: "2-digit",
  hour12: false,
})
const localTick = new Intl.DateTimeFormat(undefined, {
  hour: "2-digit",
  minute: "2-digit",
  hour12: false,
})
const asDate = (time: unknown) => new Date(Number(time) * 1000)

const PALETTE = {
  // The theme's labels and grid; prices as in price.tsx (emerald-700 and
  // red-700 light, -400 dark); ice blue for the cursor (D-201).
  light: {
    text: "#3D5C68",
    grid: "#D5E7ED",
    up: "#007A55",
    down: "#C10007",
    cursor: "#0A6383",
  },
  dark: {
    text: "#A3BEC8",
    grid: "#163542",
    up: "#00D492",
    down: "#FF6467",
    cursor: "#78D7F5",
  },
}

/** Candles drawn from the fills the tape holds (W1.4); fills without a block
 * time (before protocol version 2) are left out. */
export function PriceChart({
  market,
  units,
}: {
  market: number
  units: MarketUnits
}) {
  const tape = useTape(market)
  const [seconds, setSeconds] = useState<number>(10)
  const box = useRef<HTMLDivElement>(null)
  const chart = useRef<IChartApi | null>(null)
  const series = useRef<ISeriesApi<"Candlestick"> | null>(null)
  // Fit the view once per interval and chart, then leave the user's zoom alone.
  const fitted = useRef<string | null>(null)
  const { resolvedTheme } = useTheme()
  const colors = PALETTE[resolvedTheme === "dark" ? "dark" : "light"]

  const data = useMemo(
    () => candles(tape.data?.trades ?? [], seconds, units.priceNumber),
    [tape.data, seconds, units]
  )

  useEffect(() => {
    if (!box.current) return
    const c = createChart(box.current, {
      autoSize: true,
      layout: {
        background: { type: ColorType.Solid, color: "transparent" },
        textColor: colors.text,
      },
      grid: {
        vertLines: { color: colors.grid },
        horzLines: { color: colors.grid },
      },
      crosshair: {
        vertLine: { color: colors.cursor, labelBackgroundColor: colors.cursor },
        horzLine: { color: colors.cursor, labelBackgroundColor: colors.cursor },
      },
      timeScale: {
        timeVisible: true,
        secondsVisible: true,
        tickMarkFormatter: (time: unknown) => localTick.format(asDate(time)),
      },
      localization: {
        // Same grouping as the book and trades (marketUnits): commas, a dot.
        priceFormatter: (p: number) =>
          p.toLocaleString("en-US", {
            minimumFractionDigits: units.priceDecimals,
            maximumFractionDigits: units.priceDecimals,
          }),
        timeFormatter: (time: unknown) => localTime.format(asDate(time)),
      },
    })
    series.current = c.addSeries(CandlestickSeries, {
      upColor: colors.up,
      downColor: colors.down,
      borderVisible: false,
      wickUpColor: colors.up,
      wickDownColor: colors.down,
    })
    chart.current = c
    fitted.current = null
    return () => {
      c.remove()
      chart.current = null
      series.current = null
    }
  }, [colors, units.priceDecimals])

  useEffect(() => {
    series.current?.setData(
      data.map(({ time, open, high, low, close }) => ({
        time: time as UTCTimestamp,
        open,
        high,
        low,
        close,
      }))
    )
    const key = `${seconds}`
    if (data.length > 0 && fitted.current !== key) {
      chart.current?.timeScale().fitContent()
      fitted.current = key
    }
  }, [data, colors, seconds])

  return (
    <Card className="h-full min-h-0 gap-2 overflow-hidden">
      <CardHeader className="shrink-0">
        <CardTitle>
          Price ({units.base.symbol}/{units.quote.symbol})
        </CardTitle>
        <div className="flex gap-1" role="group" aria-label="Candle interval">
          {INTERVALS.map((i) => (
            <Button
              key={i.label}
              size="xs"
              variant={seconds === i.seconds ? "secondary" : "ghost"}
              aria-pressed={seconds === i.seconds}
              onClick={() => setSeconds(i.seconds)}
            >
              {i.label}
            </Button>
          ))}
        </div>
      </CardHeader>
      <CardContent className="min-h-0 flex-1">
        <div className="relative h-full min-h-0 w-full">
          <div ref={box} className="absolute inset-0" />
          {data.length === 0 ? (
            <p className="absolute inset-0 grid place-items-center text-sm text-muted-foreground">
              No trades to chart yet.
            </p>
          ) : null}
        </div>
      </CardContent>
    </Card>
  )
}
