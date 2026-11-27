/** What the component tests' hooks return; reset by `resetFake`. */
import {
  type AccountView,
  type Action,
  type Asset,
  type BookView,
  type Market,
  type OrdersPage,
  type TradesPage,
  marketUnits,
} from "@sagittarius/sdk"
import { mock } from "bun:test"

import type { Trust } from "@/lib/trust"
import type { Verification } from "@/lib/verifier"
import type { Wallet } from "@/lib/wallet"
import type { Connector } from "@/lib/wallets/types"

export const BTC: Asset = { id: 0, symbol: "BTC", decimals: 8 }
export const USDC: Asset = { id: 1, symbol: "USDC", decimals: 6 }
/** The devnet market: lots of 0.0001 BTC, ticks of 0.01 USDC per BTC. */
export const MARKET: Market = {
  id: 0,
  base: 0,
  quote: 1,
  lotSize: 10_000n,
  tickValue: 1n,
  minLots: 1n,
  makerFeeBps: 10,
  takerFeeBps: 20,
}
export const UNITS = marketUnits(MARKET, [BTC, USDC])
export const ACCOUNT = "ab".repeat(32)
const STAMP = { height: 120n, stateRoot: null, certified: 118n }

function wallet(): Wallet & { submitted: Action[][] } {
  const submitted: Action[][] = []
  return {
    mode: "key",
    account: ACCOUNT,
    context: { chainId: new Uint8Array(32), version: 2 },
    contextError: null,
    entries: [],
    blocked: null,
    create: mock(async () => {}),
    import: mock(async () => {}),
    export: mock(async () => "{}"),
    forget: mock(async () => {}),
    session: null,
    connected: false,
    agent: { kind: "loading" },
    agentKey: null,
    connect: mock(async () => {}),
    disconnect: mock(async () => {}),
    approve: mock(async () => {}),
    revoke: mock(async () => {}),
    fund: mock(async () => "cd".repeat(32)),
    submit: mock((actions: Action[]) => void submitted.push(actions)),
    submitted,
  }
}

function trust(): Trust {
  return {
    lie: null,
    paused: false,
    report: mock(() => {}),
    confirm: mock(() => {}),
  }
}

function verification(): Verification {
  return {
    state: "ready",
    account: undefined,
    orders: new Map(),
    agents: new Map(),
    refused: new Map(),
  }
}

export const fake = {
  wallet: wallet(),
  trust: trust(),
  verification: verification(),
  connectors: [] as readonly Connector[],
  account: undefined as AccountView | undefined,
  orders: undefined as OrdersPage | undefined,
  fills: undefined as TradesPage | undefined,
  book: undefined as BookView | undefined,
  markets: undefined as { assets: Asset[]; markets: Market[] } | undefined,
}

export function resetFake() {
  fake.wallet = wallet()
  fake.trust = trust()
  fake.verification = verification()
  fake.connectors = []
  fake.account = {
    ...STAMP,
    account: ACCOUNT,
    nonce: 3n,
    openOrders: 0,
    balances: [
      { asset: 0, available: 100_000_000n, locked: 0n },
      { asset: 1, available: 99_957_498_913n, locked: 6_300_000n },
    ],
    agents: [],
  }
  fake.orders = { ...STAMP, orders: [], next: null }
  fake.fills = { ...STAMP, trades: [], next: null, truncated: false }
  fake.book = {
    ...STAMP,
    market: 0,
    bids: [{ price: 6_390_000n, lots: 4n }],
    asks: [{ price: 6_400_000n, lots: 5n }],
  }
  fake.markets = { assets: [BTC, USDC], markets: [MARKET] }
}
