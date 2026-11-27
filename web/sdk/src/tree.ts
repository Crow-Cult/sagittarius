/**
 * Commitment version 2 (docs/orderbook.md, "Commitment version 2", D-202):
 * the keys of state elements, and the check of a proof of presence or of
 * absence against a certified root.
 *
 * ```text
 * path(key)     = H_state-key(key)              bits from the most significant
 * leaf(path, e) = H_state-leaf(path ‖ e)
 * node(l, r)    = H_state-node(l ‖ r)           an empty subtree is 32 zero bytes
 * StateProof    = siblings Vec<[32]> (≤ 256, root first) ‖ 0x00 | 0x01 ‖ element Bytes (≤ 128)
 * ```
 */
import { DecodeError, type Reader, Writer, decodeExact } from "./codec.ts"
import { digest } from "./domain.ts"
import { equalBytes } from "./hex.ts"
import { type OrderId, writeOrderId } from "./orderbook.ts"

export const MAX_SIBLINGS = 256
export const MAX_ELEMENT = 128
const EMPTY = new Uint8Array(32)

/** Each kind's tag and the length of its key, the identity prefix. */
const KEY_LENGTH: Readonly<Record<number, number>> = {
  1: 33,
  2: 37,
  3: 5,
  4: 19,
  5: 65,
  // Stake (D-220): registration, bond, unbonding, caught, served, burnt, epoch.
  6: 33,
  7: 33,
  8: 41,
  9: 33,
  10: 33,
  11: 5,
  12: 9,
}

/** The key of a state element; `undefined` if it is not one. */
export function elementKey(element: Uint8Array): Uint8Array | undefined {
  const length = KEY_LENGTH[element[0] ?? -1]
  if (length === undefined || element.length <= length) return undefined
  return element.slice(0, length)
}

export function nonceKey(account: Uint8Array): Uint8Array {
  return new Writer().u8(1).raw(account, 32).finish()
}

export function balanceKey(account: Uint8Array, asset: number): Uint8Array {
  return new Writer().u8(2).raw(account, 32).u32(asset).finish()
}

export function orderKey(market: number, id: OrderId): Uint8Array {
  return writeOrderId(new Writer().u8(4).u32(market), id).finish()
}

/** An agent's record for an account (D-212): `0x05 ‖ account ‖ agent`. */
export function agentKey(account: Uint8Array, agent: Uint8Array): Uint8Array {
  return new Writer().u8(5).raw(account, 32).raw(agent, 32).finish()
}

/**
 * A validator's stake element of kind `tag` (D-220): `tag ‖ validator`, for
 * registration (`0x06`), bond (`0x07`), caught (`0x09`) and served (`0x0A`).
 */
export function validatorKey(tag: number, validator: Uint8Array): Uint8Array {
  return new Writer().u8(tag).raw(validator, 32).finish()
}

/** Unbonding funds asked at `requestedAt`: `0x08 ‖ validator ‖ requested_at`. */
export function unbondingKey(validator: Uint8Array, requestedAt: bigint): Uint8Array {
  return new Writer().u8(8).raw(validator, 32).u64(requestedAt).finish()
}

export function treePath(key: Uint8Array): Uint8Array {
  return digest("state-key", key)
}

export function treeLeaf(path: Uint8Array, element: Uint8Array): Uint8Array {
  const preimage = new Uint8Array(path.length + element.length)
  preimage.set(path)
  preimage.set(element, path.length)
  return digest("state-leaf", preimage)
}

export function treeNode(left: Uint8Array, right: Uint8Array): Uint8Array {
  const preimage = new Uint8Array(64)
  preimage.set(left)
  preimage.set(right, 32)
  return digest("state-node", preimage)
}

function bit(path: Uint8Array, i: number): number {
  return ((path[i >> 3] ?? 0) >> (7 - (i & 7))) & 1
}

export interface StateProof {
  /** From the root down. */
  readonly siblings: readonly Uint8Array[]
  /** What ends the path: an element, or `undefined` for an empty subtree. */
  readonly terminal: Uint8Array | undefined
}

export function readStateProof(r: Reader): StateProof {
  const siblings = r.seq(MAX_SIBLINGS, (s) => s.raw(32))
  const tag = r.u8()
  if (tag === 0) return { siblings, terminal: undefined }
  if (tag === 1) return { siblings, terminal: r.bytesField(MAX_ELEMENT) }
  throw new DecodeError(`proof end tag ${tag}`)
}

export function decodeStateProof(bytes: Uint8Array): StateProof {
  return decodeExact(bytes, readStateProof)
}

export class ProofError extends Error {
  override name = "ProofError"
}

/**
 * Checks `proof` for `key` against `root`: the element under `key`, or
 * `undefined` when the key holds none; throws [`ProofError`] when the proof
 * does not hold.
 */
export function verifyStateProof(
  root: Uint8Array,
  key: Uint8Array,
  proof: StateProof
): Uint8Array | undefined {
  const depth = proof.siblings.length
  if (depth > MAX_SIBLINGS) throw new ProofError("too many siblings")
  const path = treePath(key)
  let current: Uint8Array = EMPTY
  let present: Uint8Array | undefined
  if (proof.terminal !== undefined) {
    if (proof.terminal.length > MAX_ELEMENT) throw new ProofError("element too long")
    const otherKey = elementKey(proof.terminal)
    if (otherKey === undefined) throw new ProofError("not a state element")
    const other = treePath(otherKey)
    for (let i = 0; i < depth; i++) {
      if (bit(other, i) !== bit(path, i)) throw new ProofError("the element is not on the path")
    }
    current = treeLeaf(other, proof.terminal)
    if (equalBytes(otherKey, key)) present = proof.terminal
  }
  for (let i = depth - 1; i >= 0; i--) {
    const sibling = proof.siblings[i] as Uint8Array
    current = bit(path, i) === 0 ? treeNode(current, sibling) : treeNode(sibling, current)
  }
  if (!equalBytes(current, root)) throw new ProofError("the proof does not reach the root")
  return present
}

/** The root of a set of elements, from the definition (for tests and tools). */
export function treeRoot(elements: readonly Uint8Array[]): Uint8Array {
  const items = elements.map((e) => {
    const key = elementKey(e)
    if (key === undefined) throw new ProofError("not a state element")
    return { path: treePath(key), element: e }
  })
  const subtree = (list: typeof items, depth: number): Uint8Array => {
    if (list.length === 0) return EMPTY
    if (list.length === 1) {
      const only = list[0] as (typeof items)[number]
      return treeLeaf(only.path, only.element)
    }
    return treeNode(
      subtree(list.filter((x) => bit(x.path, depth) === 0), depth + 1),
      subtree(list.filter((x) => bit(x.path, depth) === 1), depth + 1)
    )
  }
  return subtree(items, 0)
}
