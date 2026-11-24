"use client"

/**
 * The landing's live data (W2, D-200). Self-contained on purpose: it reads
 * through the SDK and the app's `/api/node` proxy (D-180) and imports nothing
 * else from the app, so the landing can move to its own site with this
 * folder (set `NODE_API_BASE` there).
 */
import {
  type MarketUnits,
  NodeClient,
  type NodeStatus,
  type Trade,
  marketUnits,
} from "@sagittarius/sdk"
import { useQuery } from "@tanstack/react-query"

import { newestFirst } from "./cursor"

export const NODE_API_BASE = "/api/node"
const node = new NodeClient({ baseUrl: NODE_API_BASE })

/** Once a second, and never in a hidden tab (D-182's rule, at half its pace). */
const live = {
  refetchInterval: 1_000,
  refetchIntervalInBackground: false,
  retry: false,
} as const

export function useNetwork() {
  return useQuery<NodeStatus>({
    queryKey: ["landing", "status"],
    queryFn: () => node.status(),
    ...live,
  })
}

/** The first market and its units: the devnet's BTC/USDC. */
export function useFirstMarket() {
  return useQuery<{ id: number; name: string; units: MarketUnits } | null>({
    queryKey: ["landing", "market"],
    queryFn: async () => {
      const view = await node.markets()
      const market = view.markets[0]
      if (!market) return null
      const units = marketUnits(market, view.assets)
      return {
        id: market.id,
        name: `${units.base.symbol}/${units.quote.symbol}`,
        units,
      }
    },
    staleTime: 60_000,
    retry: false,
  })
}

/** The market's latest fills, newest first; self-trade cancels (size 0,
 * D-114) are not trades. */
export function useLatestTrades(market: number | undefined, limit = 6) {
  return useQuery<Trade[]>({
    queryKey: ["landing", "trades", market, limit],
    queryFn: async () => {
      const page = await node.trades(market as number, { limit: 20 })
      return page.trades
        .filter((t) => t.size > 0n)
        .sort(newestFirst)
        .slice(0, limit)
    },
    enabled: market !== undefined,
    ...live,
  })
}
