/** W4.7 (D-215): Solana wallets through the Wallet Standard, against stand-in wallets. */
import { describe, expect, test } from "bun:test"
import { ed25519 } from "@noble/curves/ed25519.js"
import {
  type WalletOp,
  publicKeyOf,
  solanaMessage,
  toHex,
  verifyWalletAction,
} from "@sagittarius/sdk"
import { getWallets } from "@wallet-standard/app"
import type { Wallet, WalletAccount } from "@wallet-standard/base"

import { solanaConnector, usableSolanaWallet, watchSolana } from "./solana"
import { type Connector, WalletDeclined, WalletSignatureError } from "./types"

const ctx = { chainId: new Uint8Array(32).fill(0x44), version: 4 }
const seed = new Uint8Array(32).fill(0x21)
const op: WalletOp = {
  kind: "approve",
  agent: publicKeyOf(new Uint8Array(32).fill(0x31)),
  name: "Phone",
}

/** A Wallet Standard wallet signing with `key`; `tamper` changes the message first. */
function standardWallet(
  name: string,
  over: {
    key?: Uint8Array
    tamper?: (m: Uint8Array) => Uint8Array
    refuse?: boolean
    features?: string[]
    chains?: `${string}:${string}`[]
  } = {}
): Wallet & { signed: Uint8Array[] } {
  const signed: Uint8Array[] = []
  const account: WalletAccount = {
    address: "Base58AddressOfTheKey",
    publicKey: publicKeyOf(seed),
    chains: ["solana:devnet"],
    features: ["solana:signMessage"],
  }
  const all: Record<string, unknown> = {
    "standard:connect": {
      version: "1.0.0",
      connect: async () => {
        if (over.refuse) throw new Error("User rejected the request.")
        return { accounts: [account] }
      },
    },
    "solana:signMessage": {
      version: "1.0.0",
      signMessage: async ({ message }: { message: Uint8Array }) => {
        signed.push(message)
        const m = over.tamper ? over.tamper(message) : message
        return [{ signedMessage: m, signature: ed25519.sign(m, over.key ?? seed) }]
      },
    },
  }
  const features = Object.fromEntries(
    Object.entries(all).filter(([k]) => (over.features ?? Object.keys(all)).includes(k))
  )
  return {
    version: "1.0.0",
    name,
    icon: "data:image/svg+xml;base64,AA==",
    chains: over.chains ?? ["solana:mainnet", "solana:devnet"],
    features,
    accounts: [],
    signed,
  } as Wallet & { signed: Uint8Array[] }
}

describe("the Wallet Standard registry", () => {
  test("only wallets on Solana that connect and sign messages are listed", () => {
    expect(usableSolanaWallet(standardWallet("Phantom"))).toBe(true)
    expect(usableSolanaWallet(standardWallet("No sign", { features: ["standard:connect"] }))).toBe(false)
    expect(usableSolanaWallet(standardWallet("Sui", { chains: ["sui:mainnet"] }))).toBe(false)
    let listed: Connector[] = []
    const off = watchSolana((c) => (listed = c))
    const unregister = getWallets().register(
      standardWallet("Phantom"),
      standardWallet("Sui", { chains: ["sui:mainnet"] })
    )
    expect(listed.map((c) => [c.id, c.scheme])).toEqual([["standard:Phantom", "solana"]])
    unregister()
    expect(listed).toEqual([])
    off()
  })
})

describe("connecting and signing", () => {
  test("raw text by default, the off-chain envelope for a Ledger; both verify", async () => {
    const w = standardWallet("Phantom")
    const wallet = await solanaConnector(w).connect()
    expect(wallet.label).toBe("Base58AddressOfTheKey")
    expect(toHex(wallet.owner.address)).toBe(toHex(publicKeyOf(seed)))
    const raw = await wallet.sign(ctx, 3n, op)
    expect(raw.proof).toMatchObject({ scheme: "solana", format: "raw-text" })
    expect(verifyWalletAction(ctx, raw)).toBe(true)
    expect(toHex(w.signed[0] as Uint8Array)).toBe(
      toHex(solanaMessage(ctx, wallet.owner.address, 3n, op, "raw-text"))
    )
    const ledger = await wallet.sign(ctx, 3n, op, { ledger: true })
    expect(ledger.proof).toMatchObject({ format: "offchain-v1" })
    expect(verifyWalletAction(ctx, ledger)).toBe(true)
    expect((w.signed[1] as Uint8Array)[0]).toBe(0xff)
  })

  test("a changed message or another key is refused before sending", async () => {
    const tampered = await solanaConnector(
      standardWallet("Prefixing", { tamper: (m) => new Uint8Array([0x20, ...m]) })
    ).connect()
    await expect(tampered.sign(ctx, 0n, op)).rejects.toBeInstanceOf(WalletSignatureError)
    const other = await solanaConnector(
      standardWallet("Other key", { key: new Uint8Array(32).fill(9) })
    ).connect()
    await expect(other.sign(ctx, 0n, op)).rejects.toBeInstanceOf(WalletSignatureError)
  })

  test("a refusal reads as declined", async () => {
    await expect(solanaConnector(standardWallet("No", { refuse: true })).connect()).rejects.toBeInstanceOf(
      WalletDeclined
    )
  })
})
