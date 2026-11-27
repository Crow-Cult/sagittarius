/** E8.6 (D-199): the marks and the lie rule, without React. */
import { describe, expect, test } from "bun:test"
import type {
  AccountView,
  OrdersPage,
  RestingOrder,
  VerifiedAccount,
  VerifiedAgent,
  VerifiedOrder,
} from "@sagittarius/sdk"
import { fromHex } from "@sagittarius/sdk"

import {
  Shown,
  UNVERIFIED,
  accountLies,
  accountMarks,
  agentLie,
  agentMark,
  confirmedPast,
  newestLie,
  pausedBy,
  fields,
  markText,
  orderLie,
  orderMark,
} from "./verification"

const ME = "ab".repeat(32)
const live = (
  height: bigint,
  over: Partial<AccountView> = {}
): AccountView => ({
  height,
  stateRoot: null,
  certified: height - (height % 10n),
  account: ME,
  nonce: 4n,
  openOrders: 1,
  balances: [
    { asset: 0, available: 100n, locked: 5n },
    { asset: 1, available: 7n, locked: 0n },
  ],
  agents: [],
  ...over,
})
const proven: VerifiedAccount = {
  height: 120n,
  epoch: 0n,
  nonce: 4n,
  balances: [
    { asset: 0, available: 100n, locked: 5n },
    { asset: 1, available: 7n, locked: 0n },
  ],
}
const NONE = new Map<string, string>()

describe("the account's marks", () => {
  test("verified at the proven height while the live values equal it", () => {
    const m = accountMarks(live(124n), proven, NONE)
    expect(m.nonce).toEqual({ kind: "verified", height: 120n })
    expect(m.balances.get(0)).toEqual({ kind: "verified", height: 120n })
    expect(m.balances.get(1)).toEqual({ kind: "verified", height: 120n })
  })

  test("unverified before a proof or when a value changed since; an older view equal to the proof is verified", () => {
    const none = accountMarks(live(124n), undefined, NONE)
    expect([none.nonce, none.balances.size]).toEqual([UNVERIFIED, 2])
    expect(none.balances.get(0)).toEqual(UNVERIFIED)
    const changed = accountMarks(
      live(125n, {
        nonce: 5n,
        balances: [
          { asset: 0, available: 90n, locked: 15n },
          { asset: 1, available: 7n, locked: 0n },
        ],
      }),
      proven,
      NONE
    )
    expect(changed.nonce).toEqual(UNVERIFIED)
    expect(changed.balances.get(0)).toEqual(UNVERIFIED)
    expect(changed.balances.get(1)).toEqual({ kind: "verified", height: 120n })
    expect(accountMarks(live(119n), proven, NONE).nonce).toEqual({
      kind: "verified",
      height: 120n,
    })
  })

  test("refused where a field was refused, whatever the values", () => {
    const refused = new Map([[fields.balance(1), "a lie"]])
    const m = accountMarks(live(124n), proven, refused)
    expect(m.balances.get(1)).toEqual({ kind: "refused", reason: "a lie" })
    expect(m.balances.get(0)).toEqual({ kind: "verified", height: 120n })
  })

  test("refusing everything refuses every value, those not yet shown too (E8.7)", () => {
    const all = new Map([[fields.all, "a forged link"]])
    const m = accountMarks(live(124n, { balances: [] }), proven, all)
    expect(m.nonce).toEqual({ kind: "refused", reason: "a forged link" })
    expect([...m.balances.values()]).toEqual([
      { kind: "refused", reason: "a forged link" },
      { kind: "refused", reason: "a forged link" },
    ])
    // With nothing proven or shown, any asset is refused all the same.
    expect(accountMarks(undefined, undefined, all).other).toEqual({
      kind: "refused",
      reason: "a forged link",
    })
    expect(accountMarks(undefined, undefined, NONE).other).toEqual(UNVERIFIED)
  })

  test("an asset only the node shows is never verified", () => {
    const m = accountMarks(
      live(124n, {
        balances: [
          ...live(124n).balances,
          { asset: 9, available: 1n, locked: 0n },
        ],
      }),
      proven,
      NONE
    )
    expect(m.balances.get(9)).toEqual(UNVERIFIED)
  })
})

describe("the lie rule: only what the node showed for exactly the proven height", () => {
  test("the same values, or another height, are no lie", () => {
    expect(accountLies(proven, live(120n))).toEqual([])
    expect(accountLies(proven, undefined)).toEqual([])
    // At 121 the balance may honestly have changed.
    expect(accountLies(proven, live(121n, { nonce: 9n }))).toEqual([])
  })

  test("a nonce, a balance or a stray asset shown at that height are lies, each named", () => {
    const lies = accountLies(
      proven,
      live(120n, {
        nonce: 3n,
        balances: [
          { asset: 0, available: 100n, locked: 5n },
          { asset: 1, available: 1_000_007n, locked: 0n },
          { asset: 7, available: 1n, locked: 0n },
        ],
      })
    )
    expect(lies.map((l) => l.field)).toEqual([
      fields.nonce,
      fields.balance(1),
      fields.balance(7),
    ])
    expect(lies[1]!.reason).toContain("1000007 available")
    // The amount in orders is proven too.
    expect(
      accountLies(
        proven,
        live(120n, {
          balances: [
            { asset: 0, available: 100n, locked: 6n },
            { asset: 1, available: 7n, locked: 0n },
          ],
        })
      ).map((l) => l.field)
    ).toEqual([fields.balance(0)])
    // A balance the node leaves out counts as zero.
    expect(
      accountLies(proven, live(120n, { balances: [proven.balances[0]!] })).map(
        (l) => l.field
      )
    ).toEqual([fields.balance(1)])
  })
})

describe("orders", () => {
  const id = { height: 100n, txIndex: 0, actionIndex: 1 }
  const order: RestingOrder = {
    order: id,
    market: 0,
    side: "ask",
    owner: ME,
    price: 650n,
    remaining: 3n,
  }
  const provenOrder: VerifiedOrder = {
    height: 120n,
    epoch: 0n,
    market: 0,
    order: id,
    resting: { owner: fromHex(ME), side: "ask", price: 650n, remaining: 3n },
  }
  const page = (height: bigint, orders: RestingOrder[]): OrdersPage => ({
    height,
    stateRoot: null,
    certified: 120n,
    orders,
    next: null,
  })

  test("verified while the live order is the proven one; unverified otherwise", () => {
    expect(orderMark(order, provenOrder, NONE)).toEqual({
      kind: "verified",
      height: 120n,
    })
    expect(orderMark({ ...order, remaining: 2n }, provenOrder, NONE)).toEqual(
      UNVERIFIED
    )
    expect(orderMark(order, undefined, NONE)).toEqual(UNVERIFIED)
    expect(orderMark(order, { ...provenOrder, resting: null }, NONE)).toEqual(
      UNVERIFIED
    )
    const refused = new Map([[fields.order(0, id), "a lie"]])
    expect(orderMark(order, provenOrder, refused)).toEqual({
      kind: "refused",
      reason: "a lie",
    })
    expect(
      orderMark(order, provenOrder, new Map([[fields.all, "a forged link"]]))
    ).toEqual({ kind: "refused", reason: "a forged link" })
  })

  test("a listed order the root does not hold, or holds otherwise, at that height is a lie", () => {
    expect(orderLie(provenOrder, page(120n, [order]))).toBeUndefined()
    expect(
      orderLie(provenOrder, page(121n, [{ ...order, remaining: 9n }]))
    ).toBeUndefined()
    expect(orderLie(provenOrder, page(120n, []))).toBeUndefined()
    expect(
      orderLie({ ...provenOrder, resting: null }, page(120n, [order]))?.reason
    ).toContain("does not hold")
    for (const changed of [
      { remaining: 9n },
      { price: 651n },
      { side: "bid" as const },
      { owner: "cd".repeat(32) },
    ]) {
      expect(
        orderLie(provenOrder, page(120n, [{ ...order, ...changed }]))?.field
      ).toBe(fields.order(0, id))
    }
    // Another market's order with the same ID is not this one.
    expect(
      orderLie(
        provenOrder,
        page(120n, [{ ...order, market: 1, remaining: 9n }])
      )
    ).toBeUndefined()
  })
})

test("answers are kept by the height they name: the first one, the newest few", () => {
  const shown = new Shown<string>(3)
  shown.record(10n, "a")
  shown.record(10n, "b")
  expect(shown.at(10n)).toBe("a")
  for (const h of [11n, 12n, 13n]) shown.record(h, `${h}`)
  expect(shown.size).toBe(3)
  expect(shown.at(10n)).toBeUndefined()
  expect(shown.at(13n)).toBe("13")
})

test("each mark reads as words", () => {
  expect(markText(UNVERIFIED)).toMatch(/^Unverified/)
  expect(markText({ kind: "verified", height: 1_200n })).toBe(
    "Verified at height 1,200 against the certified state"
  )
  expect(markText({ kind: "refused", reason: "x" })).toBe("Refused: x")
})

test("a caught lie pauses signing until confirmed; the same value again does not, another does", () => {
  const balance = { field: fields.balance(1), reason: "shown 9 at 120" }
  const later = { field: fields.balance(1), reason: "shown 9 at 130" }
  const nonce = { field: fields.nonce, reason: "shown 3 at 130" }
  let confirmed: ReadonlySet<string> = new Set()
  expect(pausedBy(null, confirmed)).toBe(false)
  let lie = newestLie(null, balance)
  expect(pausedBy(lie, confirmed)).toBe(true)
  expect(newestLie(lie, { ...balance })).toBe(lie)
  confirmed = confirmedPast(confirmed, lie)
  expect(pausedBy(lie, confirmed)).toBe(false)
  lie = newestLie(lie, later)
  expect(lie).toBe(later)
  expect(pausedBy(lie, confirmed)).toBe(false)
  lie = newestLie(lie, nonce)
  expect(pausedBy(lie, confirmed)).toBe(true)
})

describe("agents (W4.7, D-214)", () => {
  const KEY = "cd".repeat(32)
  const agent = {
    key: KEY,
    name: "Laptop",
    approval: 2n,
    expiresAt: 9_000n,
    nonce: 5n,
  }
  const record = {
    approval: 2n,
    expiresAt: 9_000n,
    nonce: 5n,
    name: "Laptop",
  }
  const at = (record: VerifiedAgent["record"]): VerifiedAgent => ({
    height: 120n,
    epoch: 0n,
    record,
  })

  test("verified while the listed agent is the proven one; unverified otherwise", () => {
    expect(agentMark(agent, at(record), NONE)).toEqual({
      kind: "verified",
      height: 120n,
    })
    expect(agentMark(agent, undefined, NONE)).toEqual(UNVERIFIED)
    expect(agentMark(agent, at(null), NONE)).toEqual(UNVERIFIED)
    for (const changed of [
      { nonce: 6n },
      { name: "Phone" },
      { approval: 3n },
      { expiresAt: 9_001n },
    ]) {
      expect(agentMark({ ...agent, ...changed }, at(record), NONE)).toEqual(
        UNVERIFIED
      )
    }
    const refused = new Map([[fields.agent(KEY), "no"]])
    expect(agentMark(agent, at(record), refused)).toEqual({
      kind: "refused",
      reason: "no",
    })
    expect(
      agentMark(agent, at(record), new Map([[fields.all, "link"]]))
    ).toEqual({ kind: "refused", reason: "link" })
  })

  test("a listed agent the root does not hold, or holds otherwise, at that height is a lie", () => {
    const shown = live(120n, { agents: [agent] })
    expect(agentLie(KEY, at(record), shown)).toBeUndefined()
    expect(agentLie(KEY, at(record), live(121n, { agents: [] }))).toBeUndefined()
    expect(agentLie(KEY, at(record), live(120n))).toBeUndefined()
    expect(agentLie(KEY, at(null), shown)?.reason).toMatch(
      /does not hold/
    )
    expect(
      agentLie(KEY, at({ ...record, nonce: 4n }), shown)
    ).toEqual({
      field: fields.agent(KEY),
      reason:
        "the node listed an agent at height 120 other than the one its certified root holds",
    })
  })
})
