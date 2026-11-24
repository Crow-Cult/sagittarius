/**
 * The protocol context every signed statement starts with (D-24):
 * `chain_id [32] ‖ protocol_version u16`. Clients take both from the chain
 * they talk to.
 */
import { Writer } from "./codec.ts"

export interface ProtocolContext {
  readonly chainId: Uint8Array
  readonly version: number
}

export function writeContext(w: Writer, context: ProtocolContext): Writer {
  return w.raw(context.chainId, 32).u16(context.version)
}
