/**
 * Domain-separated BLAKE3 (D-10): `digest(domain, data)` is BLAKE3 in
 * derive-key mode with the domain's context string, as `types::domain`
 * defines them. Only the domains a client needs are here.
 */
import { blake3 } from "@noble/hashes/blake3.js"

export const DOMAINS = {
  "protocol-config": "sagittarius 2026-10-30 v0 protocol-config",
  transaction: "sagittarius 2026-10-30 v0 transaction",
  "account-id": "sagittarius 2026-10-31 v0 account-id",
  "transaction-signature": "sagittarius 2026-10-31 v0 transaction-signature",
} as const

export type Domain = keyof typeof DOMAINS

const encoder = new TextEncoder()
const contexts = Object.fromEntries(
  Object.entries(DOMAINS).map(([name, context]) => [name, encoder.encode(context)])
) as Record<Domain, Uint8Array>

export function digest(domain: Domain, data: Uint8Array): Uint8Array {
  return blake3(data, { context: contexts[domain] })
}
