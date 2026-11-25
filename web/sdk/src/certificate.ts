/**
 * State certificates (D-127 to D-129, D-203) and validator sets, as a light
 * client checks them (M8, E8.5): a quorum of the epoch's stake signed one
 * claim about the state at a certified height.
 *
 * ```text
 * ValidatorEntry   = id [32] ‖ public_key [32] ‖ power u64      id = H_validator-id(public_key)
 * set hash         = H_validator-set(epoch u64 ‖ Vec<ValidatorEntry>)
 * StateClaim       = height u64 ‖ block_id [32] ‖ commitment u8 ‖ state_root [32]
 *                    ‖ next_set_hash [32]        (at heights k · epoch_length, k > 0, version 2)
 * StateStatement   = context ‖ epoch u64 ‖ StateClaim, signed as H_state-signature(statement)
 * StateCertificate = epoch u64 ‖ StateClaim ‖ signers u128 ‖ 0x00 ‖ signature [64] per signer
 * EpochLink        = StateCertificate ‖ next validators Vec<ValidatorEntry>
 * ```
 */
import { ed25519 } from "@noble/curves/ed25519.js"

import { DecodeError, type Reader, Writer } from "./codec.ts"
import { type ProtocolContext, writeContext } from "./context.ts"
import { digest } from "./domain.ts"
import { equalBytes, toHex } from "./hex.ts"
import { verifyStatement } from "./signature.ts"

export const MAX_VALIDATORS = 128
/** Heights divisible by this are certified (D-128). */
export const CERTIFY_EVERY = 10n
export const COMMITMENT_LTHASH = 1
export const COMMITMENT_TREE = 2

export class CertificateError extends Error {
  override name = "CertificateError"
}

export interface ValidatorEntry {
  readonly id: Uint8Array
  readonly publicKey: Uint8Array
  readonly power: bigint
}

export interface ValidatorSet {
  readonly epoch: bigint
  /** In ascending ID order: a signer's index is its position. */
  readonly entries: readonly ValidatorEntry[]
  readonly total: bigint
  /** `W - (W - 1) / 3`: the least power that certifies. */
  readonly quorum: bigint
}

export function writeValidatorEntry(w: Writer, v: ValidatorEntry): Writer {
  return w.raw(v.id, 32).raw(v.publicKey, 32).u64(v.power)
}

export function readValidatorEntry(r: Reader): ValidatorEntry {
  return { id: r.raw(32), publicKey: r.raw(32), power: r.u64() }
}

export function readValidatorEntries(r: Reader): ValidatorEntry[] {
  return r.seq(MAX_VALIDATORS, readValidatorEntry)
}

/** `H_validator-set(epoch ‖ entries)`, what a boundary claim names (D-152). */
export function setHash(epoch: bigint, entries: readonly ValidatorEntry[]): Uint8Array {
  const w = new Writer().u64(epoch).seq(entries, writeValidatorEntry)
  return digest("validator-set", w.finish())
}

function compare(a: Uint8Array, b: Uint8Array): number {
  for (let i = 0; i < Math.min(a.length, b.length); i++) {
    const d = (a[i] as number) - (b[i] as number)
    if (d !== 0) return d
  }
  return a.length - b.length
}

/**
 * The set of `epoch` from `entries`, checked as genesis and set changes are
 * (D-142, D-162): one to 128 entries in ascending ID order, each ID derived
 * from its key, each key a canonical point not of small order, each power
 * positive.
 */
export function validatorSet(epoch: bigint, entries: readonly ValidatorEntry[]): ValidatorSet {
  if (entries.length === 0 || entries.length > MAX_VALIDATORS) {
    throw new CertificateError(`a set of ${entries.length} validators`)
  }
  let total = 0n
  entries.forEach((v, i) => {
    if (!equalBytes(v.id, digest("validator-id", v.publicKey))) {
      throw new CertificateError(`validator ${i}: its ID is not its key's`)
    }
    if (i > 0 && compare((entries[i - 1] as ValidatorEntry).id, v.id) >= 0) {
      throw new CertificateError(`validator ${i}: not in ascending ID order`)
    }
    let canonical = false
    try {
      const point = ed25519.Point.fromBytes(v.publicKey, false)
      canonical = !point.isSmallOrder() && equalBytes(point.toBytes(), v.publicKey)
    } catch {
      canonical = false
    }
    if (!canonical) throw new CertificateError(`validator ${i}: not a valid key`)
    if (v.power <= 0n) throw new CertificateError(`validator ${i}: no power`)
    total += v.power
  })
  return { epoch, entries, total, quorum: total - (total - 1n) / 3n }
}

export interface StateClaim {
  readonly height: bigint
  readonly blockId: Uint8Array
  readonly commitment: number
  readonly stateRoot: Uint8Array
  /** The next set's hash, exactly at boundary heights (D-159). */
  readonly nextSetHash: Uint8Array | undefined
}

/** Whether `height` closes an epoch on a chain of `epochLength` (D-150). */
export function isBoundary(height: bigint, epochLength: bigint | undefined): boolean {
  return epochLength !== undefined && epochLength > 0n && height > 0n && height % epochLength === 0n
}

export function writeStateClaim(w: Writer, c: StateClaim): Writer {
  w.u64(c.height).raw(c.blockId, 32).u8(c.commitment).raw(c.stateRoot, 32)
  if (c.nextSetHash !== undefined) w.raw(c.nextSetHash, 32)
  return w
}

export function readStateClaim(r: Reader, epochLength: bigint | undefined): StateClaim {
  const height = r.u64()
  return {
    height,
    blockId: r.raw(32),
    commitment: r.u8(),
    stateRoot: r.raw(32),
    nextSetHash: isBoundary(height, epochLength) ? r.raw(32) : undefined,
  }
}

export interface StateCertificate {
  readonly epoch: bigint
  readonly claim: StateClaim
  /** Bit `i`: the set's validator `i` signed. */
  readonly signers: bigint
  /** One per signer, in ascending index order. */
  readonly signatures: readonly Uint8Array[]
}

function popcount(bits: bigint): number {
  let n = 0
  for (let b = bits; b > 0n; b >>= 1n) n += Number(b & 1n)
  return n
}

export function writeStateCertificate(w: Writer, c: StateCertificate): Writer {
  w.u64(c.epoch)
  writeStateClaim(w, c.claim)
  w.u128(c.signers).u8(0)
  for (const s of c.signatures) w.raw(s, 64)
  return w
}

export function readStateCertificate(r: Reader, epochLength: bigint | undefined): StateCertificate {
  const epoch = r.u64()
  const claim = readStateClaim(r, epochLength)
  const signers = r.u128()
  const tag = r.u8()
  if (tag !== 0) throw new DecodeError(`certificate proof tag ${tag}`)
  const signatures: Uint8Array[] = []
  for (let i = popcount(signers); i > 0; i--) signatures.push(r.raw(64))
  return { epoch, claim, signers, signatures }
}

export interface EpochLink {
  readonly certificate: StateCertificate
  readonly validators: readonly ValidatorEntry[]
}

export function readEpochLink(r: Reader, epochLength: bigint | undefined): EpochLink {
  return { certificate: readStateCertificate(r, epochLength), validators: readValidatorEntries(r) }
}

/** `StateStatement`: what each signer signed. */
export function stateStatement(context: ProtocolContext, epoch: bigint, claim: StateClaim): Uint8Array {
  const w = writeContext(new Writer(), context).u64(epoch)
  return writeStateClaim(w, claim).finish()
}

/** The commitments a chain certifies: 1, and 2 from version 3 (D-203). */
export function commitments(context: ProtocolContext): readonly number[] {
  return context.version >= 3 ? [COMMITMENT_LTHASH, COMMITMENT_TREE] : [COMMITMENT_LTHASH]
}

/**
 * Checks `certificate` as the node does: for `set`'s epoch, at a certified
 * height, under a commitment the chain certifies, signers within the set
 * holding a quorum of its power, and every signature valid. Returns the
 * claim; throws [`CertificateError`] otherwise.
 */
export function verifyCertificate(
  context: ProtocolContext,
  set: ValidatorSet,
  certificate: StateCertificate
): StateClaim {
  const { epoch, claim, signers, signatures } = certificate
  if (epoch !== set.epoch) {
    throw new CertificateError(`a certificate of epoch ${epoch}, checked with epoch ${set.epoch}'s set`)
  }
  if (claim.height === 0n || claim.height % CERTIFY_EVERY !== 0n) {
    throw new CertificateError(`height ${claim.height} is not certified`)
  }
  if (!commitments(context).includes(claim.commitment)) {
    throw new CertificateError(`commitment ${claim.commitment} is not certified on this chain`)
  }
  if (signers >> BigInt(set.entries.length) !== 0n) {
    throw new CertificateError("a signer outside the set")
  }
  const indices: number[] = []
  for (let i = 0; i < set.entries.length; i++) if ((signers >> BigInt(i)) & 1n) indices.push(i)
  if (indices.length !== signatures.length) throw new CertificateError("signatures and signers differ")
  const power = indices.reduce((sum, i) => sum + (set.entries[i] as ValidatorEntry).power, 0n)
  if (power < set.quorum) {
    throw new CertificateError(`signers hold ${power} of the ${set.quorum} needed`)
  }
  const statement = stateStatement(context, epoch, claim)
  indices.forEach((i, n) => {
    const v = set.entries[i] as ValidatorEntry
    if (!verifyStatement(v.publicKey, "state-signature", statement, signatures[n] as Uint8Array)) {
      throw new CertificateError(`a bad signature from validator ${toHex(v.id).slice(0, 16)}`)
    }
  })
  return claim
}
