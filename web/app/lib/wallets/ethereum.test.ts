/** W4.7 (D-215): Ethereum wallets through EIP-6963 and EIP-1193, against a stand-in provider. */
import { describe, expect, test } from "bun:test"
import { secp256k1 } from "@noble/curves/secp256k1.js"
import { keccak_256 } from "@noble/hashes/sha3.js"
import {
  type WalletOp,
  eip712Digest,
  fromHex,
  publicKeyOf,
  toHex,
  verifyWalletAction,
} from "@sagittarius/sdk"

import { typedDataDigest } from "../../../sdk/test/eip712-generic"
import { type Eip1193Provider, watchEthereum } from "./ethereum"
import { type Connector, WalletDeclined, WalletSignatureError } from "./types"

const ctx = { chainId: new Uint8Array(32).fill(0x44), version: 4 }
const secret = new Uint8Array(32).fill(0x46)
const address = `0x${toHex(keccak_256(secp256k1.getPublicKey(secret, false).subarray(1)).slice(12))}`
const op: WalletOp = {
  kind: "approve",
  agent: publicKeyOf(new Uint8Array(32).fill(0x31)),
  name: "Laptop",
}

/** What a wallet does: hash the JSON it was given, sign, answer `r ‖ s ‖ v`. */
function provider(
  over: {
    v?: (recovery: number) => number
    key?: Uint8Array
    accounts?: unknown
    refuse?: boolean
  } = {}
): Eip1193Provider & { calls: { method: string; params?: unknown[] }[] } {
  const calls: { method: string; params?: unknown[] }[] = []
  return {
    calls,
    async request(args) {
      calls.push(args)
      if (over.refuse) throw Object.assign(new Error("User rejected"), { code: 4001 })
      if (args.method === "eth_requestAccounts") return over.accounts ?? [address]
      if (args.method === "eth_signTypedData_v4") {
        const [, json] = args.params as [string, string]
        const rec = secp256k1.sign(typedDataDigest(json), over.key ?? secret, {
          prehash: false,
          format: "recovered",
        })
        const v = (over.v ?? ((r) => 27 + r))(rec[0] as number)
        return `0x${toHex(rec.subarray(1))}${v.toString(16).padStart(2, "0")}`
      }
      throw new Error(`unexpected ${args.method}`)
    },
  }
}

function announce(target: EventTarget, rdns: string, p: Eip1193Provider, icon = "data:image/svg+xml;base64,AA==") {
  target.dispatchEvent(
    Object.assign(new Event("eip6963:announceProvider"), {
      detail: { info: { uuid: rdns, name: rdns.split(".")[1], icon, rdns }, provider: p },
    })
  )
}

function found(target: EventTarget): { list: () => Connector[]; off: () => void; asked: () => number } {
  let list: Connector[] = []
  let asked = 0
  target.addEventListener("eip6963:requestProvider", () => asked++)
  const off = watchEthereum(target as Window, (c) => (list = c))
  return { list: () => list, off, asked: () => asked }
}

describe("EIP-6963 discovery", () => {
  test("asks for wallets, lists each rdns once, ignores malformed announcements and unsafe icons", () => {
    const target = new EventTarget()
    const seen = found(target)
    expect(seen.asked()).toBe(1)
    announce(target, "io.metamask", provider())
    announce(target, "io.rabby", provider(), "javascript:alert(1)")
    announce(target, "io.metamask", provider())
    target.dispatchEvent(Object.assign(new Event("eip6963:announceProvider"), { detail: { info: { name: "x" } } }))
    expect(seen.list().map((c) => [c.id, c.scheme, c.icon !== undefined])).toEqual([
      ["eip6963:io.metamask", "ethereum", true],
      ["eip6963:io.rabby", "ethereum", false],
    ])
    seen.off()
    announce(target, "com.other", provider())
    expect(seen.list()).toHaveLength(2)
  })
})

describe("connecting and signing", () => {
  async function connected(p: Eip1193Provider) {
    const target = new EventTarget()
    const seen = found(target)
    announce(target, "io.metamask", p)
    return (seen.list()[0] as Connector).connect()
  }

  test("the typed data sent is the SDK's, and the action verifies as the node checks it", async () => {
    const p = provider()
    const wallet = await connected(p)
    expect(wallet.label).toBe(address)
    expect(toHex(wallet.owner.address)).toBe(address.slice(2))
    const action = await wallet.sign(ctx, 5n, op)
    expect(verifyWalletAction(ctx, action)).toBe(true)
    const call = p.calls.at(-1) as { method: string; params: [string, string] }
    expect(call.method).toBe("eth_signTypedData_v4")
    expect(call.params[0]).toBe(address)
    expect(toHex(typedDataDigest(call.params[1]))).toBe(toHex(eip712Digest(ctx, 5n, op)))
    expect(JSON.parse(call.params[1]).domain).toEqual({ name: "Sagittarius", version: "1" })
  })

  test("v as 0 or 1 is normalized", async () => {
    const action = await (await connected(provider({ v: (r) => r }))).sign(ctx, 0n, op)
    expect(action.proof.scheme === "ethereum" && action.proof.signature[64]).toBeOneOf([27, 28])
  })

  test("a signature by another key, or not a signature, is refused before sending", async () => {
    const other = await connected(provider({ key: new Uint8Array(32).fill(7) }))
    await expect(other.sign(ctx, 0n, op)).rejects.toBeInstanceOf(WalletSignatureError)
    const garbage = await connected({ request: async (a) => (a.method === "eth_requestAccounts" ? [address] : "0x1234") })
    await expect(garbage.sign(ctx, 0n, op)).rejects.toBeInstanceOf(WalletSignatureError)
  })

  test("a refusal in the wallet reads as declined; no account is an error", async () => {
    const target = new EventTarget()
    const seen = found(target)
    announce(target, "io.metamask", provider({ refuse: true }))
    await expect((seen.list()[0] as Connector).connect()).rejects.toBeInstanceOf(WalletDeclined)
    announce(target, "io.metamask", provider({ accounts: [] }))
    await expect((seen.list()[0] as Connector).connect()).rejects.toThrow(/no account/)
    announce(target, "io.metamask", provider({ accounts: ["0x12"] }))
    await expect((seen.list()[0] as Connector).connect()).rejects.toThrow(/no Ethereum address/)
  })

  test("an address in mixed case (EIP-55) is the same account", async () => {
    const mixed = `0x${address.slice(2).toUpperCase()}`
    const wallet = await connected(provider({ accounts: [mixed] }))
    expect(toHex(wallet.owner.address)).toBe(toHex(fromHex(address.slice(2))))
  })
})
