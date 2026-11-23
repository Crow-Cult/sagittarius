/**
 * Ed25519 keys (D-10, D-142) and account IDs (D-17). A secret key is the
 * 32-byte RFC 8032 seed; on the devnet it is made and kept in the browser
 * and never sent anywhere (D-181).
 */
import { ed25519 } from "@noble/curves/ed25519.js"

import { digest } from "./domain.ts"

export function generateSecretKey(): Uint8Array {
  return ed25519.utils.randomSecretKey()
}

export function publicKeyOf(secretKey: Uint8Array): Uint8Array {
  return ed25519.getPublicKey(secretKey)
}

/** `account_id = H_account-id(public_key)`. */
export function accountId(publicKey: Uint8Array): Uint8Array {
  return digest("account-id", publicKey)
}
