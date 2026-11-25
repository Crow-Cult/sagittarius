"use client"

import { useQuery } from "@tanstack/react-query"

import { polled } from "./market-data"
import { node } from "./queries"

/** The account's nonce, balances and open-order count, polled (D-182). */
export function useAccount(account: string | null | undefined) {
  return useQuery({
    queryKey: ["account", account],
    queryFn: () => node.account(account as string),
    enabled: Boolean(account),
    ...polled,
  })
}

/** Its resting orders, oldest first, one page of `limit`. */
export function useOpenOrders(account: string | null | undefined, limit = 50) {
  return useQuery({
    queryKey: ["account", account, "orders", limit],
    queryFn: () => node.accountOrders(account as string, { limit }),
    enabled: Boolean(account),
    ...polled,
  })
}

/** How many of the account's newest fills the screens hold (the node keeps
 * 1,000 per account, D-133), and how often they are read: fills change only
 * when an order trades, so less often than the book (W3, D-208). */
export const FILLS_HELD = 1_000
export const FILLS_POLL_MS = 2_000

/** The account's newest fills, as maker or taker, for its orders' progress. */
export function useAccountFills(account: string | null | undefined) {
  return useQuery({
    queryKey: ["account", account, "fills", FILLS_HELD],
    queryFn: () => node.accountTrades(account as string, { limit: FILLS_HELD }),
    enabled: Boolean(account),
    ...polled,
    refetchInterval: FILLS_POLL_MS,
  })
}
