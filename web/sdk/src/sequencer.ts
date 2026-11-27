/**
 * Pipelined transactions from one account (W1.5): each is signed at once with
 * the next nonce and sent without waiting for the one before (D-17 nonces).
 *
 * A transaction known not to have executed (refused on submission, or a
 * stale or gapped receipt: D-145, D-148) is sent again, never one that might
 * still execute. When one fails that way, the sequencer stops handing out
 * nonces until nothing is in flight, then takes the node's nonce afresh and
 * re-signs the failed ones, in their first order, before anything newer.
 *
 * A transaction the node forgets without a receipt is `lost`: it may still
 * execute later, so it is never resent. Its nonce is filled instead (W1.6,
 * D-195): an empty transaction (the caller's `filler`) is signed with the
 * same nonce and sent. Whichever of the two runs uses the nonce, so the
 * transactions after it, which would otherwise wait behind the gap, go
 * through. The filler's receipt settles the lost one: applied means it did
 * not run; stale means its nonce was used first, by it or another sender of
 * this account's transactions.
 *
 * Pure: the caller signs, submits, polls receipts and reads the node's nonce,
 * and reports back.
 */
import type { Receipt } from "./orderbook.ts"

export type EntryState =
  /** Waiting for a nonce. */
  | "queued"
  /** Given a nonce: the caller signs and submits it. */
  | "sending"
  /** Admitted by the node; waiting for its receipt. */
  | "admitted"
  /** Did not execute; sent again after the next resync. */
  | "retrying"
  /** Executed: the receipt says how (an applied receipt may reject actions). */
  | "done"
  /** Will not execute and will not be retried. */
  | "failed"
  /** The node forgot it without a receipt: it may still execute. */
  | "lost"

export interface Entry<P> {
  readonly id: number
  readonly payload: P
  readonly nonce: bigint | undefined
  readonly state: EntryState
  readonly attempts: number
  readonly txId: string | undefined
  readonly receipt: Receipt | undefined
  readonly error: string | undefined
  /** For an empty transaction filling a lost one's nonce: the lost one's id. */
  readonly fills: number | undefined
}

export interface ToSend<P> {
  readonly id: number
  readonly nonce: bigint
  readonly payload: P
}

export class Sequencer<P> {
  private entries = new Map<number, Entry<P>>()
  private next: bigint | undefined
  private resyncing = false
  /** Entries to send again after a resync, oldest first. */
  private retry: number[] = []
  private ids = 0

  constructor(private readonly maxAttempts = 3) {}

  private update(id: number, change: Partial<Entry<P>>): Entry<P> {
    const e = this.entries.get(id)
    if (!e) throw new RangeError(`no entry ${id}`)
    const next = { ...e, ...change }
    this.entries.set(id, next)
    return next
  }

  /** Every entry, oldest first. */
  list(): Entry<P>[] {
    return [...this.entries.values()]
  }

  get(id: number): Entry<P> | undefined {
    return this.entries.get(id)
  }

  add(payload: P): number {
    const id = ++this.ids
    this.entries.set(id, {
      id,
      payload,
      nonce: undefined,
      state: "queued",
      attempts: 0,
      txId: undefined,
      receipt: undefined,
      error: undefined,
      fills: undefined,
    })
    return id
  }

  private inFlight(): boolean {
    return this.list().some((e) => e.state === "sending" || e.state === "admitted")
  }

  /** Whether the caller should read the account's nonce from the node now. */
  needsNonce(): boolean {
    return this.next === undefined || (this.resyncing && !this.inFlight())
  }

  /** The node's nonce for the account: at the start, or after a failure
   * once nothing is in flight. */
  nonceIs(nonce: bigint): void {
    if (this.next !== undefined && !(this.resyncing && !this.inFlight())) return
    this.next = nonce
    if (this.resyncing) {
      this.resyncing = false
      for (const id of this.retry) {
        const e = this.entries.get(id)
        if (!e) continue
        if (e.fills !== undefined && e.nonce !== undefined && nonce > e.nonce) {
          // Something used the nonce meanwhile: nothing left to fill.
          this.settle(e, false)
          continue
        }
        if (e.attempts >= this.maxAttempts) {
          this.update(id, {
            state: "failed",
            error: `${e.error}; gave up after ${e.attempts} attempts`,
          })
          if (e.fills !== undefined) {
            this.update(e.fills, { error: "the node forgot it, and its nonce could not be filled" })
          }
        } else if (e.fills !== undefined) {
          this.update(id, { state: "queued", txId: undefined }) // the same nonce
        } else {
          this.update(id, { state: "queued", nonce: undefined, txId: undefined })
        }
      }
      this.retry = []
    }
  }

  /** Queued entries given nonces, in order, to sign and submit now: fillers
   * with the nonce they fill, then the rest with the next ones. */
  take(): ToSend<P>[] {
    if (this.next === undefined || this.resyncing) return []
    const queued = this.list()
      .filter((e) => e.state === "queued")
      .sort((a, b) => a.id - b.id)
    const fillers = queued.filter((e) => e.fills !== undefined)
    const sent = fillers.map((e) => {
      const nonce = e.nonce as bigint
      this.update(e.id, { state: "sending", attempts: e.attempts + 1 })
      return { id: e.id, nonce, payload: e.payload }
    })
    // Nonces a filler holds are not given to anything else.
    const held = new Set(
      this.list()
        .filter((e) => e.fills !== undefined && ["queued", "sending", "admitted"].includes(e.state))
        .map((e) => e.nonce as bigint)
    )
    return sent.concat(
      queued
        .filter((e) => e.fills === undefined)
        .map((e) => {
          let nonce = this.next as bigint
          while (held.has(nonce)) nonce += 1n
          this.next = nonce + 1n
          this.update(e.id, { state: "sending", nonce, attempts: e.attempts + 1 })
          return { id: e.id, nonce, payload: e.payload }
        })
    )
  }

  submitted(id: number, txId: string): void {
    this.update(id, { state: "admitted", txId })
  }

  /** It did not execute: resend it after a resync. */
  private failedForNow(id: number, error: string): void {
    this.update(id, { state: "retrying", error })
    if (!this.retry.includes(id)) this.retry.push(id)
    this.retry.sort((a, b) => a - b)
    this.resyncing = true
  }

  /** The node refused it on submission (it never entered the mempool). */
  refused(id: number, error: string): void {
    this.failedForNow(id, `refused: ${error}`)
  }

  /** A filler's outcome, and through it the lost transaction's. */
  private settle(filler: Entry<P>, tookIt: boolean): void {
    this.update(filler.id, {
      state: "done",
      error: tookIt ? undefined : "not needed: the nonce was already used",
    })
    if (filler.fills === undefined) return
    if (tookIt) {
      this.update(filler.fills, {
        state: "failed",
        error: "did not run: the node forgot it and an empty transaction took its nonce",
      })
    } else {
      this.update(filler.fills, {
        state: "done",
        error: "its nonce was used before the filler: it ran, unless another tab used the nonce",
      })
    }
  }

  /** Its receipt, from `/tx/{id}`. */
  receipt(id: number, receipt: Receipt): void {
    const e = this.update(id, { receipt })
    if (e.fills !== undefined) {
      switch (receipt.kind) {
        case "stale":
          return this.settle(e, false)
        case "gapped":
          // An earlier nonce is missing; after a resync it is sent again.
          return this.failedForNow(id, `gapped nonce (expected ${receipt.expected})`)
        case "bad-signature":
        case "malformed":
          this.update(id, { state: "failed", error: receipt.kind })
          this.update(e.fills, { error: "the node forgot it, and its nonce could not be filled" })
          return
        default:
          return this.settle(e, true)
      }
    }
    switch (receipt.kind) {
      case "stale":
        // Its nonce was used by another transaction: this one did not run.
        return this.failedForNow(id, `stale nonce (expected ${receipt.expected})`)
      case "gapped":
        return this.failedForNow(id, `gapped nonce (expected ${receipt.expected})`)
      case "bad-signature":
        this.update(id, { state: "failed", error: "bad signature" })
        return
      case "malformed":
        // A malformed body still uses its nonce (D-124).
        this.update(id, { state: "failed", error: "malformed" })
        return
      case "agent-refused":
        // D-212: an agent unknown, approved again or expired did not use
        // its nonce, and nothing after it can run until the agent is
        // approved again: final, and the nonce is read again. An action
        // outside the agent's scope used its nonce.
        this.update(id, { state: "failed", error: `agent refused: ${receipt.refusal}` })
        if (receipt.refusal !== "not-permitted") this.resyncing = true
        return
      default:
        this.update(id, { state: "done" })
    }
  }

  /** The node no longer knows it and gave no receipt: it may still
   * execute, so it is not resent; `filler` (an empty body) is sent with its
   * nonce instead. A lost filler is replaced by another, within the
   * attempt limit. */
  lost(id: number, filler: P): void {
    const e = this.get(id)
    if (!e) throw new RangeError(`no entry ${id}`)
    const target = e.fills ?? id
    if (e.fills !== undefined && e.attempts >= this.maxAttempts) {
      this.update(id, { state: "failed", error: `lost; gave up after ${e.attempts} attempts` })
      this.update(target, { error: "the node forgot it, and its nonce could not be filled" })
      return
    }
    this.update(id, {
      state: "lost",
      error:
        e.fills === undefined
          ? "the node forgot it; an empty transaction is taking its nonce"
          : "the node forgot it; sending another",
    })
    if (e.nonce === undefined) return
    const fid = ++this.ids
    this.entries.set(fid, {
      id: fid,
      payload: filler,
      nonce: e.nonce,
      state: "queued",
      attempts: e.fills !== undefined ? e.attempts : 0,
      txId: undefined,
      receipt: undefined,
      error: undefined,
      fills: target,
    })
  }
}
