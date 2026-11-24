/**
 * The transaction envelope (D-17):
 *
 *     Transaction = sender [32] ‖ nonce u64 ‖ body Bytes ‖ signature [64]
 *     signed      = H_transaction-signature(context ‖ sender ‖ nonce ‖ body Bytes)
 *     id          = H_transaction(context ‖ sender ‖ nonce ‖ body Bytes)
 *
 * On protocol version 2 a block carries each transaction as a payload entry
 * `0x00 ‖ Transaction` (D-157); `POST /tx` takes the bare transaction.
 */
import { ed25519 } from "@noble/curves/ed25519.js"

import { Reader, Writer, decodeExact, encode } from "./codec.ts"
import { type ProtocolContext, writeContext } from "./context.ts"
import { digest } from "./domain.ts"
import { publicKeyOf } from "./keys.ts"

/** The node's `max_tx_bytes` default (64 KiB) bounds a body. */
export const MAX_BODY_BYTES = 64 * 1024

export interface Transaction {
  readonly sender: Uint8Array
  readonly nonce: bigint
  readonly body: Uint8Array
  readonly signature: Uint8Array
}

function preimage(
  context: ProtocolContext,
  sender: Uint8Array,
  nonce: bigint,
  body: Uint8Array
): Uint8Array {
  return encode((w) => writeContext(w, context).raw(sender, 32).u64(nonce).bytes(body))
}

export function signTransaction(
  context: ProtocolContext,
  secretKey: Uint8Array,
  nonce: bigint,
  body: Uint8Array
): Transaction {
  const sender = publicKeyOf(secretKey)
  const signed = digest("transaction-signature", preimage(context, sender, nonce, body))
  return { sender, nonce, body, signature: ed25519.sign(signed, secretKey) }
}

/** Whether `tx`'s signature is the sender's over its statement. */
export function verifyTransaction(context: ProtocolContext, tx: Transaction): boolean {
  const signed = digest("transaction-signature", preimage(context, tx.sender, tx.nonce, tx.body))
  try {
    return ed25519.verify(tx.signature, signed, tx.sender)
  } catch {
    return false
  }
}

export function transactionId(context: ProtocolContext, tx: Transaction): Uint8Array {
  return digest("transaction", preimage(context, tx.sender, tx.nonce, tx.body))
}

export function writeTransaction(w: Writer, tx: Transaction): Writer {
  return w.raw(tx.sender, 32).u64(tx.nonce).bytes(tx.body).raw(tx.signature, 64)
}

export function encodeTransaction(tx: Transaction): Uint8Array {
  return encode((w) => writeTransaction(w, tx))
}

export function readTransaction(r: Reader): Transaction {
  const sender = r.raw(32)
  const nonce = r.u64()
  const body = r.bytesField(MAX_BODY_BYTES)
  const signature = r.raw(64)
  return { sender, nonce, body, signature }
}

export function decodeTransaction(bytes: Uint8Array): Transaction {
  return decodeExact(bytes, readTransaction)
}

/** Version 2's payload entry for a transaction (D-157). */
export function transactionEntry(tx: Transaction): Uint8Array {
  return encode((w) => writeTransaction(w.u8(0), tx))
}
