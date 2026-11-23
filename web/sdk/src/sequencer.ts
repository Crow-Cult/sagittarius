/**
 * Pipelined transactions from one account (W1.5): each is signed at once with
 * the next nonce and sent without waiting for the one before (D-17 nonces).
 *
 * A transaction known not to have executed (refused on submission, or a
 * stale or gapped receipt: D-145, D-148) is sent again, never one that might
 * still execute. When one fails that way, the sequencer stops handing out
 * nonces until nothing is in flight, then takes the node's nonce afresh and
 * re-signs the failed ones, in their first order, before anything newer. A
 * transaction the node forgets without a receipt is `lost`: it may still
 * execute later, so it is not resent; the user decides.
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
        if (e.attempts >= this.maxAttempts) {
          this.update(id, {
            state: "failed",
            error: `${e.error}; gave up after ${e.attempts} attempts`,
          })
        } else {
          this.update(id, { state: "queued", nonce: undefined, txId: undefined })
        }
      }
      this.retry = []
    }
  }

  /** Queued entries given nonces, in order, to sign and submit now. */
  take(): ToSend<P>[] {
    if (this.next === undefined || this.resyncing) return []
    const queued = this.list()
      .filter((e) => e.state === "queued")
      .sort((a, b) => a.id - b.id)
    return queued.map((e) => {
      const nonce = this.next as bigint
      this.next = nonce + 1n
      this.update(e.id, { state: "sending", nonce, attempts: e.attempts + 1 })
      return { id: e.id, nonce, payload: e.payload }
    })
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

  /** Its receipt, from `/tx/{id}`. */
  receipt(id: number, receipt: Receipt): void {
    this.update(id, { receipt })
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
      default:
        this.update(id, { state: "done" })
    }
  }

  /** The node no longer knows it and gave no receipt. */
  lost(id: number): void {
    this.update(id, { state: "lost", error: "the node forgot it; it may still execute" })
  }
}
