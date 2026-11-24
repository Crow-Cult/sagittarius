/**
 * A chain's protocol context from its genesis configuration, the bytes of
 * `genesis.hex` (D-24, D-28): `chain_id = H_protocol-config(config)`, and the
 * configuration starts with its protocol version, a u16.
 */
import { Reader } from "./codec.ts"
import type { ProtocolContext } from "./context.ts"
import { digest } from "./domain.ts"

export function contextOfGenesis(config: Uint8Array): ProtocolContext {
  return { chainId: digest("protocol-config", config), version: new Reader(config).u16() }
}
