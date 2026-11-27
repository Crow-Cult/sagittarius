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
  // A light client's (M8, E8.5): validator IDs and sets, state statements,
  // and the commitment version 2 tree (D-202).
  "validator-id": "sagittarius 2026-10-30 v0 validator-id",
  "validator-set": "sagittarius 2026-10-30 v0 validator-set",
  "state-signature": "sagittarius 2026-11-07 v0 state-signature",
  "state-key": "sagittarius 2026-11-24 v0 state-key",
  "state-leaf": "sagittarius 2026-11-24 v0 state-leaf",
  "state-node": "sagittarius 2026-11-24 v0 state-node",
  // Wallet accounts and agent keys (W4, D-209, D-212).
  "wallet-account-id": "sagittarius 2026-11-26 v0 wallet-account-id",
  "wallet-action": "sagittarius 2026-11-26 v0 wallet-action",
  "agent-transaction": "sagittarius 2026-11-26 v0 agent-transaction",
  "agent-signature": "sagittarius 2026-11-26 v0 agent-signature",
  // Stake (M9, D-220): a validator key naming its operator, and IDs of
  // registrations and evidence.
  "operator-registration": "sagittarius 2026-11-27 v0 operator-registration",
  registration: "sagittarius 2026-11-27 v0 registration",
  evidence: "sagittarius 2026-11-27 v0 evidence",
} as const

export type Domain = keyof typeof DOMAINS

const encoder = new TextEncoder()
const contexts = Object.fromEntries(
  Object.entries(DOMAINS).map(([name, context]) => [name, encoder.encode(context)])
) as Record<Domain, Uint8Array>

export function digest(domain: Domain, data: Uint8Array): Uint8Array {
  return blake3(data, { context: contexts[domain] })
}
