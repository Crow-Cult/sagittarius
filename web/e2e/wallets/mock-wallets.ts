/**
 * W4.7 (D-215): two wallets for the end-to-end suite, injected into the page
 * before the app loads (`tests/wallets.ts` bundles this file for the
 * browser). Each is backed by a test key and does what a real wallet does,
 * apart from asking the trader, and counts what it would have asked:
 *
 * - **"Test Ethereum"**, an EIP-1193 provider announced through EIP-6963.
 *   It hashes `eth_signTypedData_v4`'s JSON with a generic EIP-712 encoder,
 *   not the SDK's, and answers `r ‖ s ‖ v`.
 * - **"Test Solana"**, a Wallet Standard wallet with `standard:connect` and
 *   `solana:signMessage`, signing whatever bytes it is given with Ed25519.
 *
 * `window.__testWallets` holds the prompts counted, by kind.
 */
import { ed25519 } from "@noble/curves/ed25519.js"
import { secp256k1 } from "@noble/curves/secp256k1.js"
import { keccak_256 } from "@noble/hashes/sha3.js"

import { typedDataDigest } from "../../sdk/test/eip712-generic.ts"

declare global {
  interface Window {
    __testWalletKeys: { ethereum: string; solana: string }
    __testWallets: { prompts: string[] }
  }
}

const hex = (b: Uint8Array) => Array.from(b, (x) => x.toString(16).padStart(2, "0")).join("")
const bytes = (h: string) => Uint8Array.from(h.match(/../g) ?? [], (b) => parseInt(b, 16))

const ALPHABET = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"
function base58(data: Uint8Array): string {
  let n = BigInt(`0x${hex(data) || "0"}`)
  let out = ""
  while (n > 0n) {
    out = (ALPHABET[Number(n % 58n)] as string) + out
    n /= 58n
  }
  for (const b of data) {
    if (b !== 0) break
    out = `1${out}`
  }
  return out
}

const ICON = "data:image/svg+xml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciLz4="
const state = { prompts: [] as string[] }
window.__testWallets = state

// ---- Ethereum: EIP-1193 through EIP-6963 ----

const ethSecret = bytes(window.__testWalletKeys.ethereum)
const ethAddress = `0x${hex(keccak_256(secp256k1.getPublicKey(ethSecret, false).subarray(1)).slice(12))}`
let ethConnected = false

const provider = {
  async request({ method, params }: { method: string; params?: unknown[] }): Promise<unknown> {
    switch (method) {
      case "eth_requestAccounts":
        state.prompts.push("ethereum:connect")
        ethConnected = true
        return [ethAddress]
      case "eth_accounts":
        return ethConnected ? [ethAddress] : []
      case "eth_signTypedData_v4": {
        const [from, json] = params as [string, string]
        if (!ethConnected || from.toLowerCase() !== ethAddress)
          throw Object.assign(new Error("unauthorized"), { code: 4100 })
        state.prompts.push(`ethereum:sign:${JSON.parse(json).primaryType}`)
        const rec = secp256k1.sign(typedDataDigest(json), ethSecret, { prehash: false, format: "recovered" })
        return `0x${hex(rec.subarray(1))}${(27 + (rec[0] as number)).toString(16)}`
      }
      default:
        throw Object.assign(new Error(`unsupported ${method}`), { code: 4200 })
    }
  },
}

const announce = () =>
  window.dispatchEvent(
    new CustomEvent("eip6963:announceProvider", {
      detail: Object.freeze({
        info: { uuid: "6f1e2a3b-0000-4000-8000-000000000001", name: "Test Ethereum", icon: ICON, rdns: "test.ethereum" },
        provider,
      }),
    })
  )
window.addEventListener("eip6963:requestProvider", announce)
announce()

// ---- Solana: the Wallet Standard ----

const solSeed = bytes(window.__testWalletKeys.solana)
const solKey = ed25519.getPublicKey(solSeed)
const account = Object.freeze({
  address: base58(solKey),
  publicKey: solKey,
  chains: ["solana:devnet"] as const,
  features: ["solana:signMessage"] as const,
})
let solConnected = false

const wallet = {
  version: "1.0.0" as const,
  name: "Test Solana",
  icon: ICON,
  chains: ["solana:mainnet", "solana:devnet"] as const,
  get accounts() {
    return solConnected ? [account] : []
  },
  features: {
    "standard:connect": {
      version: "1.0.0",
      connect: async () => {
        state.prompts.push("solana:connect")
        solConnected = true
        return { accounts: [account] }
      },
    },
    "standard:events": { version: "1.0.0", on: () => () => {} },
    "solana:signMessage": {
      version: "1.0.0",
      signMessage: async (...inputs: { account: { address: string }; message: Uint8Array }[]) =>
        inputs.map(({ account: a, message }) => {
          if (!solConnected || a.address !== account.address) throw new Error("unauthorized")
          state.prompts.push(`solana:sign:${message[0] === 0xff ? "offchain" : "text"}`)
          return { signedMessage: message, signature: ed25519.sign(message, solSeed) }
        }),
    },
  },
}

const register = (api: { register(w: unknown): unknown }) => api.register(wallet)
window.addEventListener("wallet-standard:app-ready", (e) => register((e as CustomEvent).detail))
window.dispatchEvent(
  new CustomEvent("wallet-standard:register-wallet", { detail: register })
)
