/**
 * The app server's configuration (W1.3, W1.5), from its environment:
 *
 * - `SAGITTARIUS_NODE_API`: the node's API, default `http://127.0.0.1:26700`.
 * - `SAGITTARIUS_GENESIS`: the chain's `genesis.hex`, for its signing context.
 * - `SAGITTARIUS_FAUCET_KEY_FILE`: the genesis faucet key (hex seed, as the
 *   node's key files); without it the faucet is off.
 *
 * Read on the server only; nothing here reaches the browser except the chain
 * context and the genesis configuration's bytes (public: the light client
 * starts from them, E8.5).
 */
import { readFileSync } from "node:fs"

import {
  type ProtocolContext,
  contextOfGenesis,
  fromHex,
} from "@sagittarius/sdk"

export const NODE_API =
  process.env.SAGITTARIUS_NODE_API ?? "http://127.0.0.1:26700"

function hexFile(path: string): Uint8Array {
  return fromHex(readFileSync(path, "utf8").trim())
}

let genesis: Uint8Array | null | undefined
let context: ProtocolContext | null | undefined

/** The genesis configuration's bytes, or `null` when not configured. */
export function genesisConfig(): Uint8Array | null {
  if (genesis === undefined) {
    const path = process.env.SAGITTARIUS_GENESIS
    genesis = path ? hexFile(path) : null
  }
  return genesis
}

/** The chain's context from its genesis file, or `null` when not configured. */
export function chainContext(): ProtocolContext | null {
  if (context === undefined) {
    const config = genesisConfig()
    context = config ? contextOfGenesis(config) : null
  }
  return context
}

export function faucetKey(): Uint8Array | null {
  const path = process.env.SAGITTARIUS_FAUCET_KEY_FILE
  if (!path) return null
  const seed = hexFile(path)
  if (seed.length !== 32)
    throw new Error("the faucet key file does not hold a 32-byte key")
  return seed
}
