/** W4.7 (D-215): agent keys that can't leave the browser, and the agent's state. */
import { describe, expect, test } from "bun:test"
import {
  type AgentView,
  signAgentTransactionWith,
  toHex,
  verifyAgentTransaction,
} from "@sagittarius/sdk"

import {
  type KeyStore,
  type StoredKey,
  agentKeysSupported,
  forgetAgentKey,
  keepAgentKey,
  loadAgentKey,
  newAgentKey,
} from "./agent-key"
import { PAUSED } from "./verification"
import { RENEW_BEFORE_MS, agentStatus, cannotSend, tooManyAgents } from "./wallet"

function memory(): KeyStore & { held: Map<string, unknown> } {
  const held = new Map<string, unknown>()
  return {
    held,
    get: async (a) => held.get(a),
    put: async (a, v: StoredKey) => void held.set(a, v),
    delete: async (a) => void held.delete(a),
  }
}

const ctx = { chainId: new Uint8Array(32).fill(0x44), version: 4 }
const A = "aa".repeat(32)
const B = "bb".repeat(32)

describe("agent keys", () => {
  test("are non-extractable Ed25519 keys, kept per wallet account, signing as the SDK verifies", async () => {
    expect(await agentKeysSupported()).toBe(true)
    const store = memory()
    const fresh = await newAgentKey()
    expect(fresh.privateKey.extractable).toBe(false)
    await expect(crypto.subtle.exportKey("pkcs8", fresh.privateKey)).rejects.toThrow()
    expect(await loadAgentKey(store, A)).toBeUndefined()
    const kept = await keepAgentKey(store, A, fresh)
    expect(await loadAgentKey(store, B)).toBeUndefined()
    const loaded = await loadAgentKey(store, A)
    expect(toHex(loaded?.publicKey as Uint8Array)).toBe(toHex(kept.publicKey))
    const tx = await signAgentTransactionWith(
      ctx,
      (loaded as NonNullable<typeof loaded>).signer,
      new Uint8Array(32).fill(0xaa),
      0n,
      0n,
      new Uint8Array([0, 0])
    )
    expect(verifyAgentTransaction(ctx, tx)).toBe(true)
    await forgetAgentKey(store, A)
    expect(await loadAgentKey(store, A)).toBeUndefined()
  })

  test("anything else stored under the account is not a key", async () => {
    const store = memory()
    const extractable = (await crypto.subtle.generateKey({ name: "Ed25519" }, true, ["sign"])) as CryptoKeyPair
    for (const value of [
      null,
      "key",
      { publicKey: new Uint8Array(31), privateKey: (await newAgentKey()).privateKey },
      { publicKey: new Uint8Array(32), privateKey: "not a key" },
      { publicKey: new Uint8Array(32), privateKey: extractable.privateKey },
    ]) {
      store.held.set(A, value)
      expect(await loadAgentKey(store, A)).toBeUndefined()
    }
  })
})

describe("the agent's state", () => {
  const key = { publicKey: new Uint8Array(32).fill(0xcd), signer: { publicKey: new Uint8Array(32), sign: async () => new Uint8Array() } }
  const record = (expiresAt: bigint): AgentView => ({
    key: "cd".repeat(32),
    name: "Laptop",
    approval: 0n,
    expiresAt,
    nonce: 0n,
  })
  const now = 1_000_000_000n

  test("from the browser's key and the account's agents", () => {
    expect(agentStatus(false, key, [], now)).toEqual({ kind: "unsupported" })
    expect(agentStatus(undefined, key, [], now)).toEqual({ kind: "loading" })
    expect(agentStatus(true, undefined, [], now)).toEqual({ kind: "loading" })
    expect(agentStatus(true, null, [], now)).toEqual({ kind: "none", why: "no-key" })
    expect(agentStatus(true, key, undefined, now)).toEqual({ kind: "loading" })
    expect(agentStatus(true, key, [{ ...record(now + 5n), key: "ef".repeat(32) }], now)).toEqual({
      kind: "none",
      why: "not-approved",
    })
    expect(agentStatus(true, key, [record(now)], now)).toEqual({ kind: "none", why: "expired" })
    expect(agentStatus(true, key, [record(now + RENEW_BEFORE_MS)], now)).toMatchObject({
      kind: "ready",
      expiring: true,
    })
    expect(agentStatus(true, key, [record(now + RENEW_BEFORE_MS + 1n)], now)).toMatchObject({
      kind: "ready",
      expiring: false,
    })
  })
})

describe("what the provider refuses before signing", () => {
  const now = 1_000n
  const live = (i: number, expiresAt = now + 1n): AgentView => ({
    key: `${i}`.padStart(64, "0"),
    name: `Device ${i}`,
    approval: 0n,
    expiresAt,
    nonce: 0n,
  })

  test("a ninth live agent, but not a renewal, and not counting expired ones (D-212)", () => {
    const seven = Array.from({ length: 7 }, (_, i) => live(i))
    expect(tooManyAgents(seven, "ff".repeat(32), now)).toBe(false)
    const eight = [...seven, live(7)]
    expect(tooManyAgents(eight, "ff".repeat(32), now)).toBe(true)
    expect(tooManyAgents(eight, live(7).key, now)).toBe(false)
    expect(tooManyAgents([...seven, live(7, now)], "ff".repeat(32), now)).toBe(false)
  })

  test("paused, blocked, or an agent sending what it may not", () => {
    const place = [{ kind: "place", market: 0, side: "bid", price: 1n, size: 1n, tif: "gtc" }] as const
    const transfer = [{ kind: "transfer", asset: 0, to: new Uint8Array(32), amount: 1n }] as const
    expect(cannotSend(true, null, "wallet", [...place])).toBe(PAUSED)
    expect(cannotSend(false, "Approve first", "wallet", [...place])).toBe("Approve first")
    expect(cannotSend(false, null, "wallet", [...place])).toBeNull()
    expect(cannotSend(false, null, "wallet", [...transfer])).toMatch(/places and cancels orders only/)
    expect(cannotSend(false, null, "key", [...transfer])).toBeNull()
  })
})
