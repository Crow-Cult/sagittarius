/**
 * Preloaded for the component tests only (W1.6): a DOM from happy-dom, and
 * the app's data hooks replaced by `fake`, which each test sets. The lib
 * tests run without it: happy-dom replaces `fetch`, `Request` and
 * `Response`, which the proxy and faucet tests use from Bun.
 */
import { GlobalRegistrator } from "@happy-dom/global-registrator"
import { mock } from "bun:test"

import { fake } from "./fake"

GlobalRegistrator.register({ url: "http://app.test/" })

mock.module("@/lib/wallet", () => ({
  LOST_AFTER_MS: 20_000,
  useWallet: () => fake.wallet,
  WalletProvider: ({ children }: { children: unknown }) => children,
}))
mock.module("@/lib/account", () => ({
  useAccount: () => ({ data: fake.account }),
  useOpenOrders: () => ({ data: fake.orders }),
}))
mock.module("@/lib/queries", () => ({
  useMarkets: () => ({ data: fake.markets }),
}))
