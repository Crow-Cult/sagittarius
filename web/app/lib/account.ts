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
