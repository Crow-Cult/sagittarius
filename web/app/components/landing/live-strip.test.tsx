/** W2: the landing's live strip, from faked network data. */
import { afterEach, describe, expect, mock, test } from "bun:test"
import { type NodeStatus, type Trade, marketUnits } from "@sagittarius/sdk"
import { cleanup, render } from "@testing-library/react"

// Self-contained like the landing itself (D-200): the devnet's BTC/USDC.
const UNITS = marketUnits(
  {
    id: 0,
    base: 0,
    quote: 1,
    lotSize: 10_000n,
    tickValue: 1n,
    minLots: 1n,
    makerFeeBps: 10,
    takerFeeBps: 20,
  },
  [
    { id: 0, symbol: "BTC", decimals: 8 },
    { id: 1, symbol: "USDC", decimals: 6 },
  ]
)

const state: {
  status: { data?: NodeStatus; isError: boolean }
  trades: Trade[] | undefined
} = { status: { isError: false }, trades: undefined }

mock.module("@/components/landing/data", () => ({
  useNetwork: () => state.status,
  useFirstMarket: () => ({ data: { id: 0, name: "BTC/USDC", units: UNITS } }),
  useLatestTrades: () => ({ data: state.trades }),
}))
const { LiveStrip } = await import("./live-strip")

const STATUS: NodeStatus = {
  started: true,
  view: 4_000n,
  committed: 3_459n,
  applied: 3_459n,
  certified: 3_450n,
  epoch: 3n,
  halted: false,
  follower: false,
  peersConnected: 3,
  nextLeader: null,
}

function trade(
  cursor: string,
  side: "bid" | "ask",
  price: bigint,
  size: bigint
): Trade {
  return {
    cursor,
    market: 0,
    taker: "aa".repeat(32),
    takerSide: side,
    maker: "bb".repeat(32),
    makerOrder: { height: 1n, txIndex: 0, actionIndex: 0 },
    price,
    size,
    takerFee: 0n,
    makerFee: 0n,
    time: null,
  }
}

afterEach(cleanup)

describe("the live strip", () => {
  test("heights, how far certification trails, the epoch and the last price", () => {
    state.status = { data: STATUS, isError: false }
    state.trades = [
      trade("9.0.0.0", "ask", 6_499_896n, 1n),
      trade("8.0.0.0", "bid", 6_499_913n, 2n),
    ]
    const view = render(<LiveStrip />)
    const strip = view.getByRole("region", {
      name: "The Sagittarius devnet, live",
    })
    expect(strip.textContent).toContain("Finalized height3,459")
    expect(strip.textContent).toContain(
      "Certified by validators3,4509 heights to go"
    )
    expect(strip.textContent).toContain("Epoch3")
    expect(strip.textContent).toContain("Last BTC/USDC64,998.96")
    const rows = view
      .getByRole("list", { name: "Latest trades" })
      .querySelectorAll("li")
    expect([...rows].map((r) => r.textContent)).toEqual([
      "Sell 64,998.960.0001",
      "Buy 64,999.130.0002",
    ])
  })

  test("up to date, and a market with no trades yet", () => {
    state.status = {
      data: { ...STATUS, certified: STATUS.committed },
      isError: false,
    }
    state.trades = []
    const view = render(<LiveStrip />)
    expect(view.getByText("up to date")).toBeDefined()
    expect(view.getByText("no trades yet")).toBeDefined()
    expect(view.getByText("No trades yet.")).toBeDefined()
  })

  test("a network that does not answer is said plainly, with no stale figures", () => {
    state.status = { isError: true }
    state.trades = undefined
    const view = render(<LiveStrip />)
    expect(view.getByRole("status").textContent).toContain(
      "The devnet is not answering right now"
    )
    expect(view.queryByText("Finalized height")).toBeNull()
  })
})
