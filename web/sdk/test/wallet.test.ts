/**
 * W4.6 (D-212): the wallet checks' edges the vectors do not reach: keys
 * that cannot verify, names, signatures as wallets return them, an agent's
 * scope.
 */
import { describe, expect, test } from "bun:test"
import { ed25519 } from "@noble/curves/ed25519.js"

import {
  type WalletAction,
  agentMaySend,
  ethereumSignature,
  recoverEthereumAddress,
  publicKeyOf,
  solanaMessage,
  usableKey,
  validAgentName,
  verifyWalletAction,
} from "../src/index.ts"

const ctx = { chainId: new Uint8Array(32).fill(0x44), version: 4 }
const secret = new Uint8Array(32).fill(0x21)
const solana = publicKeyOf(secret)

function approval(agent: Uint8Array, name = "Laptop"): WalletAction {
  const op = { kind: "approve" as const, agent, name }
  const message = solanaMessage(ctx, solana, 0n, op, "raw-text")
  return {
    wallet: { scheme: "solana", address: solana },
    nonce: 0n,
    op,
    proof: { scheme: "solana", format: "raw-text", signature: ed25519.sign(message, secret) },
  }
}

describe("wallet checks at their edges", () => {
  test("an agent key that cannot verify is refused, even when the wallet signed it", () => {
    const identity = new Uint8Array(32)
    identity[0] = 1
    expect(usableKey(identity)).toBe(false)
    expect(verifyWalletAction(ctx, approval(identity))).toBe(false)
    // A non-canonical encoding of a point (y = p + 1 for y = 1, the identity's).
    const nonCanonical = new Uint8Array(32).fill(0xff)
    nonCanonical[0] = 0xee
    nonCanonical[31] = 0x7f
    expect(usableKey(nonCanonical)).toBe(false)
    const agent = publicKeyOf(new Uint8Array(32).fill(0x31))
    expect(usableKey(agent)).toBe(true)
    expect(verifyWalletAction(ctx, approval(agent))).toBe(true)
    // Another chain's context.
    expect(verifyWalletAction({ ...ctx, chainId: new Uint8Array(32).fill(0x45) }, approval(agent))).toBe(false)
  })

  test("names are 1 to 32 safe characters", () => {
    for (const good of ["Laptop", "Phone 2", "a", "work_pc-1.home", "x".repeat(32)]) {
      expect(validAgentName(good)).toBe(true)
    }
    for (const bad of ["", "x".repeat(33), "Laptop\nYes", "tab\t", "café", "a:b", "<x>"]) {
      expect(validAgentName(bad)).toBe(false)
    }
    const agent = publicKeyOf(new Uint8Array(32).fill(0x31))
    expect(verifyWalletAction(ctx, approval(agent, "Laptop\nThis key can move funds."))).toBe(false)
  })

  test("a wallet's 0x signature: v as 27/28 or 0/1, 65 bytes only", () => {
    const rs = "11".repeat(64)
    expect(ethereumSignature(`0x${rs}1b`)[64]).toBe(27)
    expect(ethereumSignature(`${rs}1c`)[64]).toBe(28)
    expect(ethereumSignature(`0x${rs}00`)[64]).toBe(27)
    expect(ethereumSignature(`0x${rs}01`)[64]).toBe(28)
    expect(() => ethereumSignature(`0x${rs}`)).toThrow()
    expect(() => ethereumSignature(`0x${rs}1b00`)).toThrow()
  })

  test("only v 27 or 28: recovery bits 2 and 3 (x = r + n) are never tried", () => {
    // With a small r, x = r + n is below p and may be a point, from which a
    // key would recover: the node refuses such v outright (D-212).
    const digest = new Uint8Array(32).fill(7)
    const s = "00".repeat(31) + "05"
    for (let r = 1; r <= 16; r++) {
      const rs = r.toString(16).padStart(64, "0") + s
      for (const v of [0, 1, 2, 3, 29, 30]) {
        const sig = Uint8Array.from((rs + v.toString(16).padStart(2, "0")).match(/../g)!, (b) => parseInt(b, 16))
        expect({ r, v, recovered: recoverEthereumAddress(digest, sig) }).toEqual({ r, v, recovered: undefined })
      }
    }
  })

  test("agents place and cancel, nothing else", () => {
    const place = { kind: "place", market: 0, side: "bid", price: 1n, size: 1n, tif: "gtc" } as const
    const cancel = { kind: "cancel", market: 0, order: { height: 1n, txIndex: 0, actionIndex: 0 } } as const
    expect(agentMaySend([place, cancel])).toBe(true)
    expect(agentMaySend([place, { kind: "transfer", asset: 0, to: new Uint8Array(32), amount: 1n }])).toBe(false)
    expect(agentMaySend([{ kind: "mint", asset: 0, to: new Uint8Array(32), amount: 1n }])).toBe(false)
  })
})
