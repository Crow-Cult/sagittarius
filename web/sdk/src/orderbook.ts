/**
 * The spot order book's client encodings (docs/orderbook.md, D-113, D-124):
 *
 *     Body   = Vec<Action>, at most 16
 *     Action = 0x00 Place ‖ market u32 ‖ side u8 ‖ price u64 ‖ size u64 ‖ tif u8
 *            | 0x01 Cancel ‖ market u32 ‖ order OrderId
 *            | 0x02 Transfer ‖ asset u32 ‖ to [32] ‖ amount u64
 *            | 0x03 Mint ‖ asset u32 ‖ to [32] ‖ amount u64
 *            | 0x04 Bond ‖ validator [32] ‖ amount u64      (version 5, D-220)
 *            | 0x05 Unbond ‖ validator [32] ‖ amount u64    (version 5)
 *     OrderId = height u64 ‖ tx_index u32 ‖ action_index u16
 *     ActionResult = 0x00 Done
 *                  | 0x01 Placed ‖ order OrderId ‖ filled u64 ‖ rested u64 ‖ Vec<Fill> ‖ end u8
 *                  | 0x02 Rejected ‖ reason u8
 *     Fill = maker OrderId ‖ maker [32] ‖ price u64 ‖ size u64 ‖ taker_fee u64 ‖ maker_fee u64
 *     Receipt = 0x00 Applied ‖ Vec<ActionResult> | 0x01 StaleNonce ‖ expected u64 ‖ got u64
 *             | 0x02 GappedNonce ‖ expected u64 ‖ got u64 | 0x03 BadSignature
 *             | 0x04 Malformed | 0x05 SetChange ‖ outcome
 *             | 0x06 AgentRefused ‖ refusal u8 | 0x07 Wallet ‖ outcome u8
 *             | 0x08 Registration ‖ outcome u8 | 0x09 Evidence ‖ outcome u8 [‖ slashed u64 ‖ rate_ppb u32]
 *
 * Prices are in ticks and sizes in lots of the market; amounts in an
 * asset's smallest unit.
 */
import { DecodeError, Reader, Writer, decodeExact, encode } from "./codec.ts"

export const MAX_ACTIONS = 16
export const MAX_SYMBOL = 16

export type Side = "bid" | "ask"
export type TimeInForce = "gtc" | "ioc" | "post-only"
export type End = "done" | "ioc-cancelled" | "match-limit"
export const REASONS = [
  "unknown-market",
  "unknown-asset",
  "too-small",
  "overflow",
  "too-many-orders",
  "book-full",
  "would-take",
  "insufficient-balance",
  "unknown-order",
  "not-owner",
  "unauthorized",
  "zero-amount",
  // Version 5's Bond and Unbond (D-220).
  "not-operator",
  "insufficient-bond",
  "key-removed",
] as const
export type Reason = (typeof REASONS)[number]

const SIDES: readonly Side[] = ["bid", "ask"]
const TIFS: readonly TimeInForce[] = ["gtc", "ioc", "post-only"]
const ENDS: readonly End[] = ["done", "ioc-cancelled", "match-limit"]

function tag<T>(list: readonly T[], value: T, what: string): number {
  const i = list.indexOf(value)
  if (i < 0) throw new RangeError(`unknown ${what} ${String(value)}`)
  return i
}

function pick<T>(list: readonly T[], code: number, what: string): T {
  const value = list[code]
  if (value === undefined) throw new DecodeError(`${what} tag ${code}`)
  return value
}

export interface OrderId {
  readonly height: bigint
  readonly txIndex: number
  readonly actionIndex: number
}

export type Action =
  | {
      readonly kind: "place"
      readonly market: number
      readonly side: Side
      readonly price: bigint
      readonly size: bigint
      readonly tif: TimeInForce
    }
  | { readonly kind: "cancel"; readonly market: number; readonly order: OrderId }
  | {
      readonly kind: "transfer"
      readonly asset: number
      readonly to: Uint8Array
      readonly amount: bigint
    }
  | {
      readonly kind: "mint"
      readonly asset: number
      readonly to: Uint8Array
      readonly amount: bigint
    }
  /** Version 5 (D-220): the sender's bond asset to the validator's bond. */
  | { readonly kind: "bond"; readonly validator: Uint8Array; readonly amount: bigint }
  /** Version 5: the validator's bond to its unbonding funds. */
  | { readonly kind: "unbond"; readonly validator: Uint8Array; readonly amount: bigint }

export interface Fill {
  readonly makerOrder: OrderId
  readonly maker: Uint8Array
  readonly price: bigint
  readonly size: bigint
  readonly takerFee: bigint
  readonly makerFee: bigint
}

export type ActionResult =
  | { readonly kind: "done" }
  | {
      readonly kind: "placed"
      readonly order: OrderId
      readonly filled: bigint
      readonly rested: bigint
      readonly fills: readonly Fill[]
      readonly end: End
    }
  | { readonly kind: "rejected"; readonly reason: Reason }

export type Receipt =
  | { readonly kind: "applied"; readonly results: readonly ActionResult[] }
  | { readonly kind: "stale"; readonly expected: bigint; readonly got: bigint }
  | { readonly kind: "gapped"; readonly expected: bigint; readonly got: bigint }
  | { readonly kind: "bad-signature" }
  | { readonly kind: "malformed" }
  /** A set-change entry's outcome (D-149), kept as its bytes. */
  | { readonly kind: "set-change"; readonly outcome: Uint8Array }
  /** An agent transaction refused by its agent's record or scope (D-212). */
  | { readonly kind: "agent-refused"; readonly refusal: AgentRefusal }
  /** What a wallet action did (D-212, D-220). */
  | { readonly kind: "wallet"; readonly outcome: WalletOutcome }
  /** What a registration did (D-220). */
  | { readonly kind: "registration"; readonly outcome: RegistrationOutcome }
  /** What evidence did (D-220): when it slashed, how much at what rate. */
  | { readonly kind: "evidence"; readonly outcome: EvidenceOutcome; readonly slashed?: bigint; readonly ratePpb?: number }

/** Receipt `0x06`'s refusals and `0x07`'s outcomes, by code (D-212, D-220). */
export const AGENT_REFUSALS = ["unknown-agent", "other-approval", "expired", "not-permitted"] as const
export type AgentRefusal = (typeof AGENT_REFUSALS)[number]
export const WALLET_OUTCOMES = [
  "approved",
  "revoked",
  "too-many-agents",
  "unknown-agent",
  "bonded",
  "unbonded",
  "not-operator",
  "insufficient-balance",
  "insufficient-bond",
  "key-removed",
  "zero-amount",
] as const
export type WalletOutcome = (typeof WALLET_OUTCOMES)[number]
/** Receipt `0x08`'s and `0x09`'s outcomes, by code (D-220). */
export const REGISTRATION_OUTCOMES = ["registered", "already-registered", "removed"] as const
export type RegistrationOutcome = (typeof REGISTRATION_OUTCOMES)[number]
export const EVIDENCE_OUTCOMES = [
  "slashed",
  "already-caught",
  "too-old",
  "unknown-epoch",
  "wrong-set",
  "not-member",
] as const
export type EvidenceOutcome = (typeof EVIDENCE_OUTCOMES)[number]

export interface Asset {
  readonly id: number
  readonly symbol: string
  readonly decimals: number
}

export interface Market {
  readonly id: number
  readonly base: number
  readonly quote: number
  /** Base units per lot. */
  readonly lotSize: bigint
  /** Quote units per lot per tick. */
  readonly tickValue: bigint
  /** Smallest order, in lots. */
  readonly minLots: bigint
  readonly makerFeeBps: number
  readonly takerFeeBps: number
}

// ----- writers and readers --------------------------------------------------

export function writeOrderId(w: Writer, id: OrderId): Writer {
  return w.u64(id.height).u32(id.txIndex).u16(id.actionIndex)
}

export function readOrderId(r: Reader): OrderId {
  return { height: r.u64(), txIndex: r.u32(), actionIndex: r.u16() }
}

export function writeAction(w: Writer, a: Action): Writer {
  switch (a.kind) {
    case "place":
      return w
        .u8(0)
        .u32(a.market)
        .u8(tag(SIDES, a.side, "side"))
        .u64(a.price)
        .u64(a.size)
        .u8(tag(TIFS, a.tif, "time in force"))
    case "cancel":
      return writeOrderId(w.u8(1).u32(a.market), a.order)
    case "transfer":
      return w.u8(2).u32(a.asset).raw(a.to, 32).u64(a.amount)
    case "mint":
      return w.u8(3).u32(a.asset).raw(a.to, 32).u64(a.amount)
    case "bond":
      return w.u8(4).raw(a.validator, 32).u64(a.amount)
    case "unbond":
      return w.u8(5).raw(a.validator, 32).u64(a.amount)
  }
}

export function readAction(r: Reader): Action {
  const kind = r.u8()
  switch (kind) {
    case 0:
      return {
        kind: "place",
        market: r.u32(),
        side: pick(SIDES, r.u8(), "side"),
        price: r.u64(),
        size: r.u64(),
        tif: pick(TIFS, r.u8(), "time in force"),
      }
    case 1:
      return { kind: "cancel", market: r.u32(), order: readOrderId(r) }
    case 2:
      return { kind: "transfer", asset: r.u32(), to: r.raw(32), amount: r.u64() }
    case 3:
      return { kind: "mint", asset: r.u32(), to: r.raw(32), amount: r.u64() }
    case 4:
      return { kind: "bond", validator: r.raw(32), amount: r.u64() }
    case 5:
      return { kind: "unbond", validator: r.raw(32), amount: r.u64() }
    default:
      throw new DecodeError(`action tag ${kind}`)
  }
}

/** A transaction body: 1 to 16 actions, in order. */
export function encodeBody(actions: readonly Action[]): Uint8Array {
  if (actions.length > MAX_ACTIONS) throw new RangeError(`at most ${MAX_ACTIONS} actions`)
  return encode((w) => w.seq(actions, writeAction))
}

export function decodeBody(bytes: Uint8Array): Action[] {
  return decodeExact(bytes, (r) => r.seq(MAX_ACTIONS, readAction))
}

function writeFill(w: Writer, f: Fill): Writer {
  return writeOrderId(w, f.makerOrder)
    .raw(f.maker, 32)
    .u64(f.price)
    .u64(f.size)
    .u64(f.takerFee)
    .u64(f.makerFee)
}

function readFill(r: Reader): Fill {
  return {
    makerOrder: readOrderId(r),
    maker: r.raw(32),
    price: r.u64(),
    size: r.u64(),
    takerFee: r.u64(),
    makerFee: r.u64(),
  }
}

export function writeActionResult(w: Writer, result: ActionResult): Writer {
  switch (result.kind) {
    case "done":
      return w.u8(0)
    case "placed":
      return writeOrderId(w.u8(1), result.order)
        .u64(result.filled)
        .u64(result.rested)
        .seq(result.fills, writeFill)
        .u8(tag(ENDS, result.end, "end"))
    case "rejected":
      return w.u8(2).u8(tag(REASONS, result.reason, "reason"))
  }
}

// A placed order's fills are bounded by the match limit (D-118); the reader
// bounds any list by what the remaining bytes could hold.
function fitting(r: Reader, itemBytes: number): number {
  return Math.floor(r.remaining / itemBytes)
}

export function readActionResult(r: Reader): ActionResult {
  const kind = r.u8()
  switch (kind) {
    case 0:
      return { kind: "done" }
    case 1: {
      const order = readOrderId(r)
      const filled = r.u64()
      const rested = r.u64()
      const fills = r.seq(fitting(r, 78), readFill)
      return { kind: "placed", order, filled, rested, fills, end: pick(ENDS, r.u8(), "end") }
    }
    case 2:
      return { kind: "rejected", reason: pick(REASONS, r.u8(), "reason") }
    default:
      throw new DecodeError(`action result tag ${kind}`)
  }
}

export function writeReceipt(w: Writer, receipt: Receipt): Writer {
  switch (receipt.kind) {
    case "applied":
      return w.u8(0).seq(receipt.results, writeActionResult)
    case "stale":
      return w.u8(1).u64(receipt.expected).u64(receipt.got)
    case "gapped":
      return w.u8(2).u64(receipt.expected).u64(receipt.got)
    case "bad-signature":
      return w.u8(3)
    case "malformed":
      return w.u8(4)
    case "set-change":
      return w.u8(5).raw(receipt.outcome)
    case "agent-refused":
      return w.u8(6).u8(AGENT_REFUSALS.indexOf(receipt.refusal))
    case "wallet":
      return w.u8(7).u8(tag(WALLET_OUTCOMES, receipt.outcome, "wallet outcome"))
    case "registration":
      return w.u8(8).u8(tag(REGISTRATION_OUTCOMES, receipt.outcome, "registration outcome"))
    case "evidence": {
      w.u8(9).u8(tag(EVIDENCE_OUTCOMES, receipt.outcome, "evidence outcome"))
      if (receipt.outcome === "slashed") w.u64(receipt.slashed ?? 0n).u32(receipt.ratePpb ?? 0)
      return w
    }
  }
}

export function encodeReceipt(receipt: Receipt): Uint8Array {
  return encode((w) => writeReceipt(w, receipt))
}

export function decodeReceipt(bytes: Uint8Array): Receipt {
  return decodeExact(bytes, (r): Receipt => {
    const kind = r.u8()
    switch (kind) {
      case 0:
        return { kind: "applied", results: r.seq(fitting(r, 1), readActionResult) }
      case 1:
        return { kind: "stale", expected: r.u64(), got: r.u64() }
      case 2:
        return { kind: "gapped", expected: r.u64(), got: r.u64() }
      case 3:
        return { kind: "bad-signature" }
      case 4:
        return { kind: "malformed" }
      case 5:
        return { kind: "set-change", outcome: r.raw(r.remaining) }
      case 6: {
        const refusal = AGENT_REFUSALS[r.u8()]
        if (refusal === undefined) throw new DecodeError("agent refusal")
        return { kind: "agent-refused", refusal }
      }
      case 7: {
        const outcome = WALLET_OUTCOMES[r.u8()]
        if (outcome === undefined) throw new DecodeError("wallet outcome")
        return { kind: "wallet", outcome }
      }
      case 8:
        return { kind: "registration", outcome: pick(REGISTRATION_OUTCOMES, r.u8(), "registration outcome") }
      case 9: {
        const outcome = pick(EVIDENCE_OUTCOMES, r.u8(), "evidence outcome")
        if (outcome !== "slashed") return { kind: "evidence", outcome }
        return { kind: "evidence", outcome, slashed: r.u64(), ratePpb: r.u32() }
      }
      default:
        throw new DecodeError(`receipt tag ${kind}`)
    }
  })
}

const utf8 = new TextEncoder()
const fromUtf8 = new TextDecoder("utf-8", { fatal: true })

export function writeAsset(w: Writer, a: Asset): Writer {
  const symbol = utf8.encode(a.symbol)
  if (symbol.length < 1 || symbol.length > MAX_SYMBOL) {
    throw new RangeError(`symbol of 1 to ${MAX_SYMBOL} bytes`)
  }
  return w.u32(a.id).bytes(symbol).u8(a.decimals)
}

export function readAsset(r: Reader): Asset {
  const id = r.u32()
  const symbol = r.bytesField(MAX_SYMBOL)
  if (symbol.length === 0) throw new DecodeError("empty symbol")
  return { id, symbol: fromUtf8.decode(symbol), decimals: r.u8() }
}

export function writeMarket(w: Writer, m: Market): Writer {
  return w
    .u32(m.id)
    .u32(m.base)
    .u32(m.quote)
    .u64(m.lotSize)
    .u64(m.tickValue)
    .u64(m.minLots)
    .u16(m.makerFeeBps)
    .u16(m.takerFeeBps)
}

export function readMarket(r: Reader): Market {
  return {
    id: r.u32(),
    base: r.u32(),
    quote: r.u32(),
    lotSize: r.u64(),
    tickValue: r.u64(),
    minLots: r.u64(),
    makerFeeBps: r.u16(),
    takerFeeBps: r.u16(),
  }
}
