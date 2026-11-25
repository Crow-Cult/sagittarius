/**
 * Ed25519 verification as the node verifies (D-137): ZIP-215 validity, so a
 * key or `R` in any encoding of a curve point is accepted and the check is
 * cofactored, `s` must be canonical, and a key of small order is refused,
 * since a signature under it proves nothing. Statements are signed as their
 * domain digest (D-10). The SDK agrees with the node on every case of
 * `crates/crypto/tests/vectors/zip215.txt` (test/vectors.test.ts).
 */
import { ed25519 } from "@noble/curves/ed25519.js"

import { type Domain, digest } from "./domain.ts"

/** 0 valid, 1 invalid key, 2 invalid signature: the vectors' verdicts. */
export type Verdict = 0 | 1 | 2

export function verdictOf(publicKey: Uint8Array, message: Uint8Array, signature: Uint8Array): Verdict {
  if (publicKey.length !== 32) return 1
  let point: ReturnType<typeof ed25519.Point.fromBytes>
  try {
    point = ed25519.Point.fromBytes(publicKey, true)
  } catch {
    return 1
  }
  if (point.isSmallOrder()) return 1
  if (signature.length !== 64) return 2
  try {
    return ed25519.verify(signature, message, publicKey, { zip215: true }) ? 0 : 2
  } catch {
    return 2
  }
}

/** Whether `signature` signs `statement` in `domain` under `publicKey`. */
export function verifyStatement(
  publicKey: Uint8Array,
  domain: Domain,
  statement: Uint8Array,
  signature: Uint8Array
): boolean {
  return verdictOf(publicKey, digest(domain, statement), signature) === 0
}
