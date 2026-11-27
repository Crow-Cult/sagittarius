/**
 * Preloaded for the component tests only (W1.6): a DOM from happy-dom, and
 * the app's data hooks replaced by `fake`, which each test sets. The lib
 * tests run without it: happy-dom replaces `fetch`, `Request` and
 * `Response`, which the proxy and faucet tests use from Bun.
 */
import { GlobalRegistrator } from "@happy-dom/global-registrator"
import { mock } from "bun:test"

import {
  accountMarks,
  agentMark,
  fields,
  orderMark,
} from "@/lib/verification"

import { fake } from "./fake"

GlobalRegistrator.register({ url: "http://app.test/" })

mock.module("@/lib/wallet", () => ({
  LOST_AFTER_MS: 20_000,
  useWallet: () => fake.wallet,
  WalletProvider: ({ children }: { children: unknown }) => children,
}))
mock.module("@/lib/account", () => ({
  FILLS_HELD: 1_000,
  FILLS_POLL_MS: 2_000,
  useAccount: () => ({ data: fake.account }),
  useOpenOrders: () => ({ data: fake.orders }),
  useAccountFills: () => ({ data: fake.fills }),
}))
mock.module("@/lib/queries", () => ({
  useMarkets: () => ({ data: fake.markets }),
  useBook: () => ({ data: fake.book }),
}))
// E8.6: what the light client proved and refused, and whether signing is
// paused, are set per test; the marks are computed by the real rules.
mock.module("@/lib/trust", () => ({
  useTrust: () => fake.trust,
  TrustProvider: ({ children }: { children: unknown }) => children,
}))
mock.module("@/lib/verifier", () => ({
  ORDERS_SHOWN: 50,
  useVerification: () => fake.verification,
  useAccountMarks: (live: Parameters<typeof accountMarks>[0]) =>
    accountMarks(live, fake.verification.account, fake.verification.refused),
  useOrderMark: (order: Parameters<typeof orderMark>[0]) =>
    orderMark(
      order,
      fake.verification.orders.get(fields.order(order.market, order.order)),
      fake.verification.refused
    ),
  useAgentMark: (agent: Parameters<typeof agentMark>[0]) =>
    agentMark(
      agent,
      fake.verification.agents.get(agent.key),
      fake.verification.refused
    ),
  VerifierProvider: ({ children }: { children: unknown }) => children,
}))
// W4.7: the wallets the page found, set per test.
mock.module("@/lib/wallets/discover", () => ({
  useConnectors: () => fake.connectors,
}))
