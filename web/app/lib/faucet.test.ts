/** D-181: the faucet mints to an account, signs with its own nonce, and
 * holds its limits. Against a local stand-in for the node. */
import { afterAll, describe, expect, test } from "bun:test"

import {
  NodeClient,
  accountId,
  decodeBody,
  decodeTransaction,
  fromHex,
  publicKeyOf,
  toHex,
  verifyTransaction,
} from "@sagittarius/sdk"

import { type FaucetLimits, createFaucet, wholeUnits } from "./faucet"

const context = { chainId: new Uint8Array(32).fill(3), version: 2 }
const secret = new Uint8Array(32).fill(5)
const faucetAccount = toHex(accountId(publicKeyOf(secret)))
const STAMP = { height: 1, state_root: null, certified: 0 }

let nodeNonce = 4n
let refuseNext = 0
let nonceReads = 0
const sent: Uint8Array[] = []
const node = Bun.serve({
  port: 0,
  async fetch(request) {
    const url = new URL(request.url)
    if (url.pathname === "/markets") {
      return Response.json({
        ...STAMP,
        assets: [
          { id: 0, symbol: "BTC", decimals: 8 },
          { id: 1, symbol: "USDC", decimals: 6 },
          { id: 2, symbol: "XYZ", decimals: 2 },
        ],
        markets: [],
      })
    }
    if (url.pathname === `/account/${faucetAccount}`) {
      nonceReads++
      return new Response(
        `{"account": "${faucetAccount}", "nonce": ${nodeNonce}, "open_orders": 0, "balances": [],
          "height": 1, "state_root": null, "certified": 0}`
      )
    }
    if (url.pathname === "/tx" && request.method === "POST") {
      const { tx } = (await request.json()) as { tx: string }
      const decoded = decodeTransaction(fromHex(tx))
      if (refuseNext > 0) {
        refuseNext--
        nodeNonce += 1n // someone else used the faucet key
        return Response.json({ error: "stale nonce" }, { status: 400 })
      }
      if (decoded.nonce !== nodeNonce)
        return Response.json({ error: "wrong nonce" }, { status: 400 })
      nodeNonce += 1n
      sent.push(fromHex(tx))
      return Response.json({ id: "ab".repeat(32), status: "admitted" })
    }
    return Response.json({ error: "no" }, { status: 404 })
  },
})
afterAll(() => node.stop(true))

const LIMITS: FaucetLimits = {
  perAccountMs: 1_000,
  perClientHour: 3,
  totalMinute: 4,
}
let clock = 0
function faucet(limits = LIMITS) {
  return createFaucet({
    node: new NodeClient({ baseUrl: `http://127.0.0.1:${node.port}` }),
    context,
    secretKey: secret,
    limits,
    now: () => clock,
  })
}
const ask = (account: string, ip = "1.1.1.1") =>
  new Request("http://app.test/api/faucet", {
    method: "POST",
    headers: { "content-type": "application/json", "x-forwarded-for": ip },
    body: JSON.stringify({ account }),
  })
const A = "0a".repeat(32)
const B = "0b".repeat(32)

describe("the faucet", () => {
  test("mints every asset to the account, signed by the faucet with its nonce", async () => {
    const f = faucet()
    const response = await f.handle(ask(A))
    expect(response.status).toBe(200)
    const tx = decodeTransaction(sent.at(-1) as Uint8Array)
    expect(tx.nonce).toBe(4n)
    expect(verifyTransaction(context, tx)).toBe(true)
    expect(decodeBody(tx.body)).toEqual([
      { kind: "mint", asset: 0, to: fromHex(A), amount: 100_000_000n },
      { kind: "mint", asset: 1, to: fromHex(A), amount: 100_000_000_000n },
      { kind: "mint", asset: 2, to: fromHex(A), amount: 100_000n },
    ])
    expect(await response.json()).toMatchObject({ id: "ab".repeat(32) })
    clock += 5_000
    await f.handle(ask(B))
    expect(decodeTransaction(sent.at(-1) as Uint8Array).nonce).toBe(5n)
  })

  test("mints are serialized and count their own nonce", async () => {
    clock = 50_000
    const f = faucet({ ...LIMITS, perClientHour: 10, totalMinute: 10 })
    const reads = nonceReads
    const before = sent.length
    // Asked at once: one nonce read, then each mint takes the next nonce.
    const statuses = await Promise.all(
      ["1a", "1b", "1c"].map(
        async (b) => (await f.handle(ask(b.repeat(32)))).status
      )
    )
    expect(statuses).toEqual([200, 200, 200])
    expect(nonceReads - reads).toBe(1)
    const nonces = sent.slice(before).map((tx) => decodeTransaction(tx).nonce)
    expect(nonces).toEqual([
      nonces[0] as bigint,
      (nonces[0] as bigint) + 1n,
      (nonces[0] as bigint) + 2n,
    ])
  })

  test("a refusal re-reads the nonce and tries once more", async () => {
    clock = 100_000
    const f = faucet()
    refuseNext = 1
    const response = await f.handle(ask("0c".repeat(32)))
    expect(response.status).toBe(200)
    expect(decodeTransaction(sent.at(-1) as Uint8Array).nonce).toBe(
      nodeNonce - 1n
    )
    refuseNext = 2
    const failed = await f.handle(ask("0d".repeat(32)))
    expect(failed.status).toBe(502)
    // Nothing was minted, so the account may ask again.
    clock += 1
    expect((await f.handle(ask("0d".repeat(32), "9.9.9.9"))).status).toBe(200)
  })

  test("limits: per account, per address, in total", async () => {
    clock = 1_000_000
    const f = faucet()
    expect((await f.handle(ask(A))).status).toBe(200)
    const again = await f.handle(ask(A, "2.2.2.2"))
    expect(again.status).toBe(429)
    expect(again.headers.get("retry-after")).toBe("1")
    expect((await f.handle(ask(B))).status).toBe(200)
    expect((await f.handle(ask("0e".repeat(32)))).status).toBe(200)
    expect((await f.handle(ask("0f".repeat(32)))).status).toBe(429) // fourth from 1.1.1.1
    expect((await f.handle(ask("1f".repeat(32), "3.3.3.3"))).status).toBe(200)
    expect((await f.handle(ask("2f".repeat(32), "4.4.4.4"))).status).toBe(429) // five in a minute
    clock += 60_001
    expect((await f.handle(ask("2f".repeat(32), "4.4.4.4"))).status).toBe(200)
  })

  test("only a well-formed account is accepted", async () => {
    const f = faucet()
    for (const body of [
      '{"account": "xyz"}',
      `{"account": "${"ab".repeat(31)}"}`,
      `{"account": "${A}00"}`,
      "{}",
      "not json",
      `{"account": "${A.toUpperCase()}"}`,
    ]) {
      const r = new Request("http://app.test/api/faucet", {
        method: "POST",
        body,
      })
      expect((await f.handle(r)).status).toBe(400)
    }
  })

  test("whole units", () => {
    const usdc = { id: 1, symbol: "USDC", decimals: 6 }
    expect(wholeUnits("100000", usdc)).toBe(100_000_000_000n)
    expect(wholeUnits("0.5", usdc)).toBe(500_000n)
    expect(() => wholeUnits("0.0000001", usdc)).toThrow("bad amount")
  })
})
