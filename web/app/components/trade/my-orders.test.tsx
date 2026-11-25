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
    expect(table.textContent).toContain("Sell65,000.000.0002")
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
})
