/** W1.6: the account's orders in a market and what this browser sent. */
import { afterEach, beforeEach, describe, expect, test } from "bun:test"
import type { Action, Entry, RestingOrder } from "@sagittarius/sdk"
import { cleanup, fireEvent, render } from "@testing-library/react"

import { ACCOUNT, UNITS, fake, resetFake } from "@/test/fake"

const { MyOrders } = await import("./my-orders")

const order = (
  height: bigint,
  market: number,
  price: bigint
): RestingOrder => ({
  order: { height, txIndex: 0, actionIndex: 0 },
  market,
  side: "ask",
  owner: ACCOUNT,
  price,
  remaining: 2n,
})

function entry(id: number, change: Partial<Entry<Action[]>>): Entry<Action[]> {
  return {
    id,
    payload: [
      {
        kind: "place",
        market: 0,
        side: "bid",
        price: 6_000_000n,
        size: 1n,
        tif: "ioc",
      },
    ],
    nonce: BigInt(id),
    state: "done",
    attempts: 1,
    txId: undefined,
    receipt: undefined,
    error: undefined,
    fills: undefined,
    ...change,
  }
}

beforeEach(resetFake)
afterEach(cleanup)

describe("my orders", () => {
  test("lists this market's resting orders, and cancel sends their ID", () => {
    fake.orders = {
      ...(fake.orders as NonNullable<typeof fake.orders>),
      orders: [order(7n, 0, 6_500_000n), order(8n, 1, 1n)],
    }
    const view = render(<MyOrders market={0} units={UNITS} />)
    const table = view.getByRole("table", { name: "Open orders" })
    // Side, price; W3: filled of the original, remaining, status.
    const cells = [
      ...table.querySelectorAll("tbody tr")[0]!.querySelectorAll("td"),
    ].map((c) => c.textContent)
    expect(cells.slice(1, 6)).toEqual([
      "Sell",
      "65,000.00",
      "0.0000 / 0.0002",
      "0.0002",
      "open",
    ])
    expect(view.getAllByRole("button", { name: "Cancel" })).toHaveLength(1)
    fireEvent.click(view.getByRole("button", { name: "Cancel" }))
    expect(fake.wallet.submitted).toEqual([
      [
        {
          kind: "cancel",
          market: 0,
          order: { height: 7n, txIndex: 0, actionIndex: 0 },
        },
      ],
    ])
  })

  test("says when there is nothing, and nothing at all without a key", () => {
    const view = render(<MyOrders market={0} units={UNITS} />)
    expect(view.getByText("No open orders in this market.")).toBeDefined()
    cleanup()
    fake.wallet = { ...fake.wallet, account: null }
    expect(
      render(<MyOrders market={0} units={UNITS} />).container.innerHTML
    ).toBe("")
  })

  test("each sent transaction reads its receipt, its error or its state", () => {
    fake.wallet = {
      ...fake.wallet,
      entries: [
        entry(7, {
          payload: [],
          fills: 6,
          state: "done",
          receipt: { kind: "applied", results: [] },
        }),
        entry(6, {
          state: "failed",
          error:
            "did not run: the node forgot it and an empty transaction took its nonce",
        }),
        entry(5, {
          state: "lost",
          error: "the node forgot it; an empty transaction is taking its nonce",
        }),
        entry(4, {
          receipt: {
            kind: "applied",
            results: [{ kind: "rejected", reason: "would-take" }],
          },
          payload: [
            {
              kind: "place",
              market: 0,
              side: "ask",
              price: 5_000_000n,
              size: 1n,
              tif: "post-only",
            },
          ],
        }),
        entry(3, {
          receipt: {
            kind: "applied",
            results: [
              {
                kind: "placed",
                order: { height: 9n, txIndex: 0, actionIndex: 0 },
                filled: 1n,
                rested: 0n,
                fills: [],
                end: "ioc-cancelled",
              },
            ],
          },
        }),
        entry(2, { state: "admitted" }),
        entry(1, {
          payload: [
            {
              kind: "cancel",
              market: 0,
              order: { height: 7n, txIndex: 2, actionIndex: 1 },
            },
          ],
          state: "retrying",
        }),
      ],
    }
    const view = render(<MyOrders market={0} units={UNITS} />)
    const items = view.getAllByRole("listitem").map((li) => li.textContent)
    expect(items).toEqual([
      "Empty transaction for nonce 7took the nonce",
      "Buy 0.0001 at 60,000.00 (ioc)did not run: the node forgot it and an empty transaction took its nonce",
      "Buy 0.0001 at 60,000.00 (ioc)the node forgot it; an empty transaction is taking its nonce",
      "Sell 0.0001 at 50,000.00 (post-only)rejected: post-only order would have traded",
      "Buy 0.0001 at 60,000.00 (ioc)placed: 1 lot filled, 0 resting, rest cancelled (IOC)",
      "Buy 0.0001 at 60,000.00 (ioc)in the mempool",
      "Cancel order 7.2.1resending",
    ])
  })

  test("each order carries its mark, and cancel waits while signing is paused", () => {
    const proven = order(7n, 0, 6_500_000n)
    fake.orders = {
      ...(fake.orders as NonNullable<typeof fake.orders>),
      orders: [proven, order(9n, 0, 6_600_000n)],
    }
    fake.verification = {
      ...fake.verification,
      orders: new Map([
        [
          "order:0:7.0.0",
          {
            height: 118n,
            epoch: 0n,
            market: 0,
            order: proven.order,
            resting: {
              owner: Uint8Array.from(Buffer.from(ACCOUNT, "hex")),
              side: "ask" as const,
              price: 6_500_000n,
              remaining: 2n,
            },
          },
        ],
      ]),
    }
    const view = render(<MyOrders market={0} units={UNITS} />)
    expect(
      view.getAllByRole("img").map((m) => m.getAttribute("data-mark"))
    ).toEqual(["verified", "unverified"])
    cleanup()
    fake.trust = { ...fake.trust, paused: true }
    fake.wallet = { ...fake.wallet, entries: [entry(1, {})] }
    const paused = render(<MyOrders market={0} units={UNITS} />)
    for (const cancel of paused.getAllByRole("button", { name: "Cancel" })) {
      expect((cancel as HTMLButtonElement).disabled).toBe(true)
    }
    expect(paused.getByText("The node's word")).toBeDefined()
  })

  test("W3: a partially filled order shows its progress and fills; closed orders their history", () => {
    const resting = { ...order(7n, 0, 6_500_000n), remaining: 2n }
    fake.orders = {
      ...(fake.orders as NonNullable<typeof fake.orders>),
      orders: [resting],
    }
    const fill = {
      cursor: "9.0.0.0",
      market: 0,
      taker: "cd".repeat(32),
      takerSide: "bid" as const,
      maker: ACCOUNT,
      makerOrder: resting.order,
      price: 6_500_000n,
      size: 1n,
      takerFee: 2n,
      makerFee: 6_500n,
      time: 1_764_000_000_000n,
    }
    fake.fills = {
      ...(fake.fills as NonNullable<typeof fake.fills>),
      trades: [fill],
    }
    // This browser placed two orders: the resting one, and one that filled
    // 1 of 2 lots and was then cancelled.
    const placed = (
      id: number,
      height: bigint,
      size: bigint
    ): Entry<Action[]> =>
      entry(id, {
        payload: [
          {
            kind: "place",
            market: 0,
            side: "ask",
            price: 6_600_000n,
            size,
            tif: "gtc",
          },
        ],
        receipt: {
          kind: "applied",
          results: [
            {
              kind: "placed",
              order: { height, txIndex: 0, actionIndex: 0 },
              filled: 0n,
              rested: size,
              fills: [],
              end: "done",
            },
          ],
        },
      })
    fake.fills = {
      ...(fake.fills as NonNullable<typeof fake.fills>),
      trades: [
        fill,
        {
          ...fill,
          cursor: "12.0.0.0",
          makerOrder: { height: 8n, txIndex: 0, actionIndex: 0 },
          price: 6_600_000n,
        },
      ],
    }
    fake.wallet = {
      ...fake.wallet,
      entries: [placed(2, 8n, 2n), placed(1, 7n, 3n)],
    }
    const view = render(<MyOrders market={0} units={UNITS} />)
    const row = view
      .getByRole("table", { name: "Open orders" })
      .querySelector("tbody tr")!
    const cells = [...row.querySelectorAll("td")].map((c) => c.textContent)
    expect(cells.slice(3, 6)).toEqual([
      "0.0001 / 0.0003",
      "0.0002",
      "partially filled",
    ])
    expect(
      view
        .getByRole("progressbar", { name: "Filled" })
        .getAttribute("aria-valuenow")
    ).toBe("33")
    expect(view.getByRole("button", { name: "Cancel rest" })).toBeDefined()
    const toggle = view.getAllByRole("button", { name: "Fills (1)" })[0]!
    expect(toggle.getAttribute("aria-expanded")).toBe("false")
    fireEvent.click(toggle)
    const fills = view.getByRole("table", { name: "Fills of order 7.0.0" })
    expect(
      [...fills.querySelectorAll("tbody td")].map((c) => c.textContent)
    ).toEqual([
      new Date(1_764_000_000_000).toISOString().slice(11, 19),
      "65,000.00",
      "0.0001",
      "0.006500 USDC",
      "maker",
    ])
    // The order filled 1 of 2 and no longer rests: cancelled after a fill.
    const history = view.getByRole("table", { name: "Order history" })
    const rows = [...history.querySelectorAll("tbody tr")].map((r) =>
      [...r.querySelectorAll("td")].slice(0, 4).map((c) => c.textContent)
    )
    expect(rows).toEqual([
      [
        "Sell",
        "66,000.00",
        "0.0001 / 0.0002",
        "partially filled, then cancelled",
      ],
    ])
  })

  test("W3: when the fills held may not reach an order's first fill, sizes are lower bounds", () => {
    fake.orders = {
      ...(fake.orders as NonNullable<typeof fake.orders>),
      orders: [order(7n, 0, 6_500_000n)],
    }
    const filled = () => {
      cleanup()
      const row = render(<MyOrders market={0} units={UNITS} />)
        .getByRole("table", { name: "Open orders" })
        .querySelector("tbody tr")!
      return row.querySelectorAll("td")[3]!.textContent
    }
    expect(filled()).toBe("0.0000 / 0.0002")
    // The node says it cut the list…
    fake.fills = { ...(fake.fills as NonNullable<typeof fake.fills>), truncated: true }
    expect(filled()).toBe("≥ 0.0000 / ≥ 0.0002")
    // …or the page holds as many fills as the node keeps (D-133).
    const someone = "cd".repeat(32)
    fake.fills = {
      ...(fake.fills as NonNullable<typeof fake.fills>),
      truncated: false,
      trades: Array.from({ length: 1_000 }, (_, i) => ({
        cursor: `${100 + i}.0.0.0`,
        market: 0,
        taker: someone,
        takerSide: "bid" as const,
        maker: ACCOUNT,
        makerOrder: { height: 50n, txIndex: 0, actionIndex: 0 },
        price: 6_500_000n,
        size: 1n,
        takerFee: 0n,
        makerFee: 0n,
        time: 0n,
      })),
    }
    expect(filled()).toBe("≥ 0.0000 / ≥ 0.0002")
  })
})
