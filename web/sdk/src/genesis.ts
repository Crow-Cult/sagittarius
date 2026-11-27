/**
 * A chain's genesis configuration, the bytes of `genesis.hex` (D-24, D-28,
 * docs/protocol.md "Genesis"): its protocol context, `chain_id =
 * H_protocol-config(config)` with the version the configuration starts with,
 * and, for a light client (D-198), what it trusts: epoch 0's validators, the
 * epoch length, and the exchange's assets and markets.
 *
 * ```text
 * GenesisConfig = protocol_version u16 ‖ validators Vec<ValidatorEntry>
 *               ‖ delta_ms u64 ‖ base_ms u64 ‖ cap_ms u64
 *               ‖ max_tx_bytes u32 ‖ max_block_txs u32 ‖ max_payload_bytes u32 ‖ max_sync_blocks u32
 *               ‖ application (version ≥ 1: 0x00 | 0x01 ‖ ExchangeGenesis) ‖ epoch_length u64 (version ≥ 2)
 * ExchangeGenesis = assets Vec<Asset> ‖ markets Vec<Market> ‖ balances Vec<account ‖ asset u32 ‖ amount u64>
 *                 ‖ fee_account [32] ‖ faucet Option<public_key> [‖ BondGenesis (version ≥ 5, D-220)]
 * BondGenesis     = bond_asset u32 ‖ min_bond u64 ‖ evidence_window_ms u64 ‖ unbonding_ms u64
 *                 ‖ Vec<validator [32] ‖ operator [32] ‖ bond u64>
 * ```
 */
import { DecodeError, Reader, decodeExact } from "./codec.ts"
import type { ProtocolContext } from "./context.ts"
import { digest } from "./domain.ts"
import { type ValidatorEntry, readValidatorEntries } from "./certificate.ts"
import { type Asset, type Market, readAsset, readMarket } from "./orderbook.ts"

export function contextOfGenesis(config: Uint8Array): ProtocolContext {
  return { chainId: digest("protocol-config", config), version: new Reader(config).u16() }
}

/** Version 5's bond section (D-220). */
export interface Bonding {
  readonly asset: number
  readonly minBond: bigint
  readonly evidenceWindowMs: bigint
  readonly unbondingMs: bigint
  readonly validators: readonly { readonly validator: Uint8Array; readonly operator: Uint8Array; readonly bond: bigint }[]
}

export interface Genesis {
  readonly context: ProtocolContext
  readonly validators: readonly ValidatorEntry[]
  /** Blocks per epoch, from version 2 (D-150). */
  readonly epochLength: bigint | undefined
  /** The exchange's, or `undefined` on the key-value application. */
  readonly exchange:
    | {
        readonly assets: readonly Asset[]
        readonly markets: readonly Market[]
        /** From version 5. */
        readonly bonding: Bonding | undefined
      }
    | undefined
}

const MANY = 1 << 20

/** Reads a whole genesis configuration exactly; trailing bytes are refused. */
export function parseGenesis(config: Uint8Array): Genesis {
  const context = contextOfGenesis(config)
  return decodeExact(config, (r) => {
    const version = r.u16()
    const validators = readValidatorEntries(r)
    for (let i = 0; i < 3; i++) r.u64()
    for (let i = 0; i < 4; i++) r.u32()
    let exchange: Genesis["exchange"]
    if (version >= 1) {
      const tag = r.u8()
      if (tag === 1) {
        const assets = r.seq(MANY, readAsset)
        const markets = r.seq(MANY, readMarket)
        r.seq(MANY, (b) => [b.raw(32), b.u32(), b.u64()])
        r.raw(32)
        r.option((b) => b.raw(32))
        let bonding: Bonding | undefined
        if (version >= 5) {
          bonding = {
            asset: r.u32(),
            minBond: r.u64(),
            evidenceWindowMs: r.u64(),
            unbondingMs: r.u64(),
            validators: r.seq(MANY, (b) => ({ validator: b.raw(32), operator: b.raw(32), bond: b.u64() })),
          }
        }
        exchange = { assets, markets, bonding }
      } else if (tag !== 0) {
        throw new DecodeError(`application tag ${tag}`)
      }
    }
    const epochLength = version >= 2 ? r.u64() : undefined
    return { context, validators, epochLength, exchange }
  })
}
