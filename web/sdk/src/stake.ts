/**
 * Stake (M9, D-217 to D-222), as the node encodes and checks it
 * (`docs/orderbook.md`, "Stake, evidence and slashing"):
 *
 *     Registration     = validator_key [32] ‖ operator [32] ‖ signature [64]   (payload entry 0x05)
 *     RegistrationStmt = context ‖ validator_key ‖ operator
 *     signature        = Ed25519(H_operator-registration(RegistrationStmt))
 *     registration_id  = H_registration(RegistrationStmt)
 *
 * and the stake state elements a light client reads:
 *
 *     0x06 ‖ validator ‖ operator [32]                                   registration
 *     0x07 ‖ validator ‖ bonded u64                                      bond
 *     0x08 ‖ validator ‖ requested_at u64 ‖ amount u64                   unbonding funds
 *     0x09 ‖ validator ‖ epoch ‖ power ‖ total ‖ offence_time ‖ base ‖ rate_ppb u32 ‖ slashed
 *     0x0A ‖ validator ‖ served_until u64
 *
 * Bond and Unbond are order-book actions (`orderbook.ts`) and wallet actions
 * (`wallet.ts`). Every encoding is checked against
 * `crates/orderbook/tests/vectors/accountability.txt` (test/vectors.test.ts).
 */
import { ed25519 } from "@noble/curves/ed25519.js"

import { DecodeError, Reader, decodeExact, encode } from "./codec.ts"
import { type ProtocolContext, writeContext } from "./context.ts"
import { digest } from "./domain.ts"
import { publicKeyOf } from "./keys.ts"
import { verifyStatement } from "./signature.ts"
import { usableKey } from "./wallet.ts"

/** Payload entry kinds from protocol version 5 (D-220). */
export const ENTRY_EVIDENCE = 0x04
export const ENTRY_REGISTRATION = 0x05

/** A validator key naming its operator account, once (D-217). */
export interface Registration {
  readonly key: Uint8Array
  readonly operator: Uint8Array
  readonly signature: Uint8Array
}

/** `H_validator-id(key)`: a validator's ID. */
export function validatorId(key: Uint8Array): Uint8Array {
  return digest("validator-id", key)
}

/** `context ‖ validator_key ‖ operator`: what the key signs. */
export function registrationStatement(context: ProtocolContext, key: Uint8Array, operator: Uint8Array): Uint8Array {
  return encode((w) => writeContext(w, context).raw(key, 32).raw(operator, 32))
}

/** `key`'s registration of `operator`, signed with the consensus key's secret. */
export function signRegistration(context: ProtocolContext, secretKey: Uint8Array, operator: Uint8Array): Registration {
  const key = publicKeyOf(secretKey)
  const signed = digest("operator-registration", registrationStatement(context, key, operator))
  return { key, operator, signature: ed25519.sign(signed, secretKey) }
}

/** Whether the key is usable (D-142) and signed the registration for `context`. */
export function verifyRegistration(context: ProtocolContext, r: Registration): boolean {
  return (
    usableKey(r.key) &&
    verifyStatement(r.key, "operator-registration", registrationStatement(context, r.key, r.operator), r.signature)
  )
}

/** Its ID in `/tx/{id}`. */
export function registrationId(context: ProtocolContext, r: Registration): Uint8Array {
  return digest("registration", registrationStatement(context, r.key, r.operator))
}

/** The payload entry `0x05 ‖ Registration`, as `POST /entry` takes it. */
export function registrationEntry(r: Registration): Uint8Array {
  return encode((w) => w.u8(ENTRY_REGISTRATION).raw(r.key, 32).raw(r.operator, 32).raw(r.signature, 64))
}

export function decodeRegistrationEntry(entry: Uint8Array): Registration {
  if (entry[0] !== ENTRY_REGISTRATION) throw new DecodeError("not a registration entry")
  return decodeExact(entry.subarray(1), (r) => ({ key: r.raw(32), operator: r.raw(32), signature: r.raw(64) }))
}

// ---- Stake state elements (D-220) ----

/** A caught key's record (D-219): removed for good. */
export interface CaughtRecord {
  readonly epoch: bigint
  readonly power: bigint
  readonly total: bigint
  /** Its epoch's end; 0 while that epoch is current. */
  readonly offenceTime: bigint
  readonly base: bigint
  readonly ratePpb: number
  readonly slashed: bigint
}

/** A stake element's validator and value, read exactly; `undefined` if it is another kind. */
export type StakeElement =
  | { readonly kind: "registration"; readonly validator: Uint8Array; readonly operator: Uint8Array }
  | { readonly kind: "bond"; readonly validator: Uint8Array; readonly bonded: bigint }
  | {
      readonly kind: "unbonding"
      readonly validator: Uint8Array
      readonly requestedAt: bigint
      readonly amount: bigint
    }
  | { readonly kind: "caught"; readonly validator: Uint8Array; readonly record: CaughtRecord }
  | { readonly kind: "served"; readonly validator: Uint8Array; readonly servedUntil: bigint }

export function readStakeElement(element: Uint8Array): StakeElement {
  return decodeExact(element, (r: Reader): StakeElement => {
    const tag = r.u8()
    const validator = r.raw(32)
    switch (tag) {
      case 0x06:
        return { kind: "registration", validator, operator: r.raw(32) }
      case 0x07:
        return { kind: "bond", validator, bonded: r.u64() }
      case 0x08:
        return { kind: "unbonding", validator, requestedAt: r.u64(), amount: r.u64() }
      case 0x09:
        return {
          kind: "caught",
          validator,
          record: {
            epoch: r.u64(),
            power: r.u64(),
            total: r.u64(),
            offenceTime: r.u64(),
            base: r.u64(),
            ratePpb: r.u32(),
            slashed: r.u64(),
          },
        }
      case 0x0a:
        return { kind: "served", validator, servedUntil: r.u64() }
      default:
        throw new DecodeError(`stake element tag ${tag}`)
    }
  })
}
