/**
 * D-199's marks and lie rule, pure so they can be tested without React
 * (E8.6). The screens show the node's live answers at once, marked
 * unverified; the light client (D-198) proves the account at the newest
 * certified height h. A value is then:
 *
 * - **verified at h** while the live value equals the proven one (it is
 *   then the value h's certified root holds, whichever answer is newer);
 * - **unverified** if it changed since h, until the next certificate;
 * - **refused** if its proof failed, or if the node showed, for exactly
 *   height h, something other than what h's certified root holds: the node
 *   lied (D-197).
 *
 * Only answers the node gave for exactly h are compared: between two
 * heights a value may change honestly, and nothing proves it did not.
 */
import type {
  AccountView,
  AgentView,
  OrderId,
  OrdersPage,
  RestingOrder,
  VerifiedAccount,
  VerifiedAgent,
  VerifiedOrder,
} from "@sagittarius/sdk"
import { toHex } from "@sagittarius/sdk"

export type Mark =
  | { readonly kind: "unverified" }
  | { readonly kind: "verified"; readonly height: bigint }
  | { readonly kind: "refused"; readonly reason: string }

export const UNVERIFIED: Mark = { kind: "unverified" }

/** What pausing (D-199) says to whatever would have signed. */
export const PAUSED =
  "Signing is paused: the node's answers were refused. Confirm in the banner to continue."

/** Answers the node gave, by the height they name; the newest `keep`. */
export class Shown<T> {
  private readonly byHeight = new Map<bigint, T>()

  constructor(private readonly keep = 128) {}

  /** The first answer for a height is the one kept. */
  record(height: bigint, value: T): void {
    if (this.byHeight.has(height)) return
    this.byHeight.set(height, value)
    if (this.byHeight.size > this.keep) {
      const oldest = [...this.byHeight.keys()].reduce((a, b) => (a < b ? a : b))
      this.byHeight.delete(oldest)
    }
  }

  at(height: bigint): T | undefined {
    return this.byHeight.get(height)
  }

  get size(): number {
    return this.byHeight.size
  }
}

/** Keys naming each verifiable value, for refused marks. */
export const fields = {
  /** E8.7: every value, when nothing the node shows can be checked (a
   * forged epoch link). */
  all: "*",
  nonce: "nonce",
  balance: (asset: number) => `balance:${asset}`,
  order: (market: number, id: OrderId) =>
    `order:${market}:${id.height}.${id.txIndex}.${id.actionIndex}`,
  /** W4.7 (D-214): an agent of the account, by its key's hex. */
  agent: (key: string) => `agent:${key}`,
} as const

/** A value the node showed that its certified root contradicts. */
export interface Lie {
  /** The `fields` key of the value. */
  readonly field: string
  readonly reason: string
}

function balanceOf(view: AccountView, asset: number) {
  const b = view.balances.find((x) => x.asset === asset)
  return { available: b?.available ?? 0n, locked: b?.locked ?? 0n }
}

/** What the node showed for exactly the proven height, against the proof. */
export function accountLies(
  proven: VerifiedAccount,
  shown: AccountView | undefined
): Lie[] {
  if (!shown || shown.height !== proven.height) return []
  const at = `at height ${proven.height}`
  const lies: Lie[] = []
  if (shown.nonce !== proven.nonce) {
    lies.push({
      field: fields.nonce,
      reason: `the node showed nonce ${shown.nonce} ${at}; its certified root holds ${proven.nonce}`,
    })
  }
  for (const b of proven.balances) {
    const s = balanceOf(shown, b.asset)
    if (s.available !== b.available || s.locked !== b.locked) {
      lies.push({
        field: fields.balance(b.asset),
        reason: `the node showed asset ${b.asset}'s balance as ${s.available} available and ${s.locked} in orders ${at}; its certified root holds ${b.available} and ${b.locked}`,
      })
    }
  }
  for (const s of shown.balances) {
    if (
      !proven.balances.some((b) => b.asset === s.asset) &&
      (s.available !== 0n || s.locked !== 0n)
    ) {
      lies.push({
        field: fields.balance(s.asset),
        reason: `the node showed a balance of asset ${s.asset}, which the chain does not have, ${at}`,
      })
    }
  }
  return lies
}

function sameOrder(a: OrderId, b: OrderId): boolean {
  return (
    a.height === b.height &&
    a.txIndex === b.txIndex &&
    a.actionIndex === b.actionIndex
  )
}

function restingEquals(
  proven: NonNullable<VerifiedOrder["resting"]>,
  live: RestingOrder
): boolean {
  return (
    toHex(proven.owner) === live.owner &&
    proven.side === live.side &&
    proven.price === live.price &&
    proven.remaining === live.remaining
  )
}

/**
 * What the node listed for exactly the proven height, against an order's
 * proof. An order missing from the list is not a lie: a page is not the
 * whole list, and the list itself is the node's word (D-197).
 */
export function orderLie(
  proven: VerifiedOrder,
  shown: OrdersPage | undefined
): Lie | undefined {
  if (!shown || shown.height !== proven.height) return undefined
  const listed = shown.orders.find(
    (o) => o.market === proven.market && sameOrder(o.order, proven.order)
  )
  if (!listed) return undefined
  const field = fields.order(proven.market, proven.order)
  const at = `at height ${proven.height}`
  if (proven.resting === null) {
    return {
      field,
      reason: `the node listed an order ${at} that its certified root does not hold`,
    }
  }
  if (!restingEquals(proven.resting, listed)) {
    return {
      field,
      reason: `the node listed an order ${at} other than the one its certified root holds`,
    }
  }
  return undefined
}

export interface AccountMarks {
  readonly nonce: Mark
  /** By asset ID. */
  readonly balances: ReadonlyMap<number, Mark>
  /** Any asset `balances` does not name: unverified, or refused with
   * everything (E8.7). */
  readonly other: Mark
}

function verifiedIf(same: boolean, height: bigint): Mark {
  return same ? { kind: "verified", height } : UNVERIFIED
}

/**
 * D-199's pause, as rules: the newest lie caught is the one shown (an
 * identical report keeps the held one); signing is paused while it is not
 * confirmed; a confirmation covers its value, so the same value refused
 * again a certificate later does not pause again, and another value does.
 */
export function newestLie(held: Lie | null, caught: Lie): Lie {
  return held && held.field === caught.field && held.reason === caught.reason
    ? held
    : caught
}

export function pausedBy(
  lie: Lie | null,
  confirmed: ReadonlySet<string>
): boolean {
  return lie !== null && !confirmed.has(lie.field)
}

export function confirmedPast(
  confirmed: ReadonlySet<string>,
  lie: Lie
): ReadonlySet<string> {
  return new Set([...confirmed, lie.field])
}

/** The marks of the live view, given the newest proof and the refused fields. */
export function accountMarks(
  live: AccountView | undefined,
  proven: VerifiedAccount | undefined,
  refused: ReadonlyMap<string, string>
): AccountMarks {
  // A shown value equal to the proven one is the value certified at h,
  // whichever answer is newer.
  const usable = live !== undefined && proven !== undefined
  const mark = (field: string, same: () => boolean): Mark => {
    const reason = refused.get(field) ?? refused.get(fields.all)
    if (reason !== undefined) return { kind: "refused", reason }
    return usable ? verifiedIf(same(), proven.height) : UNVERIFIED
  }
  const balances = new Map<number, Mark>()
  for (const b of proven?.balances ?? []) {
    balances.set(
      b.asset,
      mark(fields.balance(b.asset), () => {
        const s = balanceOf(live as AccountView, b.asset)
        return s.available === b.available && s.locked === b.locked
      })
    )
  }
  for (const s of live?.balances ?? []) {
    if (!balances.has(s.asset)) {
      balances.set(
        s.asset,
        mark(fields.balance(s.asset), () => false)
      )
    }
  }
  const all = refused.get(fields.all)
  return {
    nonce: mark(fields.nonce, () => live?.nonce === proven?.nonce),
    balances,
    other: all === undefined ? UNVERIFIED : { kind: "refused", reason: all },
  }
}

/** The mark of a live order, given its newest proof and the refused fields. */
export function orderMark(
  live: RestingOrder,
  proven: VerifiedOrder | undefined,
  refused: ReadonlyMap<string, string>
): Mark {
  const reason =
    refused.get(fields.order(live.market, live.order)) ??
    refused.get(fields.all)
  if (reason !== undefined) return { kind: "refused", reason }
  if (!proven || proven.resting === null) return UNVERIFIED
  return verifiedIf(restingEquals(proven.resting, live), proven.height)
}

function agentEquals(
  proven: NonNullable<VerifiedAgent["record"]>,
  live: AgentView
): boolean {
  return (
    proven.approval === live.approval &&
    proven.expiresAt === live.expiresAt &&
    proven.nonce === live.nonce &&
    proven.name === live.name
  )
}

/**
 * W4.7: what the node listed as the account's agent `key` for exactly the
 * proven height, against the agent's proof. As for orders, an agent missing
 * from the list is the node's word, not a lie: the list is not proven.
 */
export function agentLie(
  key: string,
  proven: VerifiedAgent,
  shown: AccountView | undefined
): Lie | undefined {
  if (!shown || shown.height !== proven.height) return undefined
  const listed = shown.agents.find((a) => a.key === key)
  if (!listed) return undefined
  const at = `at height ${proven.height}`
  if (proven.record === null) {
    return {
      field: fields.agent(key),
      reason: `the node listed an agent ${at} that its certified root does not hold`,
    }
  }
  if (!agentEquals(proven.record, listed)) {
    return {
      field: fields.agent(key),
      reason: `the node listed an agent ${at} other than the one its certified root holds`,
    }
  }
  return undefined
}

/** The mark of a listed agent, given its newest proof and the refused fields. */
export function agentMark(
  live: AgentView,
  proven: VerifiedAgent | undefined,
  refused: ReadonlyMap<string, string>
): Mark {
  const reason = refused.get(fields.agent(live.key)) ?? refused.get(fields.all)
  if (reason !== undefined) return { kind: "refused", reason }
  if (!proven || proven.record === null) return UNVERIFIED
  return verifiedIf(agentEquals(proven.record, live), proven.height)
}

/** The words a mark is read as, and shown in its tooltip. */
export function markText(mark: Mark): string {
  switch (mark.kind) {
    case "unverified":
      return "Unverified: the node's latest word, not yet covered by a certificate"
    case "verified":
      return `Verified at height ${mark.height.toLocaleString()} against the certified state`
    case "refused":
      return `Refused: ${mark.reason}`
  }
}
