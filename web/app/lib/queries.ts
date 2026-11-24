"use client"

/**
 * The market screens' reads (W1.4), through the proxy (D-180) with the SDK's
 * client (D-193), polled per D-182.
 */
import { NodeClient, type TradesPage, marketUnits } from "@sagittarius/sdk"
import { useQuery, useQueryClient } from "@tanstack/react-query"
import { useMemo } from "react"

import { KEPT_TRADES, type TradeTape, nextTape, polled } from "./market-data"

export const node = new NodeClient({ baseUrl: "/api/node" })

/** Assets and markets change only at genesis: read rarely. */
export function useMarkets() {
  return useQuery({
    queryKey: ["markets"],
    queryFn: () => node.markets(),
    staleTime: 60_000,
    refetchInterval: 60_000,
  })
}

/** One market, its assets and its units; `undefined` while loading or if unknown. */
export function useMarket(id: number) {
  const markets = useMarkets()
  const market = useMemo(() => {
    const data = markets.data
    const m = data?.markets.find((x) => x.id === id)
    return data && m
      ? { market: m, units: marketUnits(m, data.assets) }
      : undefined
  }, [markets.data, id])
  return { ...markets, market }
}

export function useStatus() {
  return useQuery({
    queryKey: ["status"],
    queryFn: () => node.status(),
    ...polled,
  })
}

export function useBook(market: number, depth: number) {
  return useQuery({
    queryKey: ["book", market, depth],
    queryFn: () => node.book(market, depth),
    ...polled,
  })
}

/** The newest fills, then only those after the last one held (D-134). */
export function useTape(market: number) {
  const client = useQueryClient()
  const key = ["tape", market] as const
  return useQuery({
    queryKey: key,
    queryFn: async (): Promise<TradeTape> => {
      const held = client.getQueryData<TradeTape>(key)
      const page: TradesPage = await node.trades(
        market,
        held?.next === undefined
          ? { limit: KEPT_TRADES }
          : { after: held.next, limit: KEPT_TRADES }
      )
      return nextTape(held, page)
    },
    ...polled,
  })
}
