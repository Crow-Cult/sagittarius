/**
 * The JSON reader, the genesis context, and NodeClient against answers shaped
 * as crates/node/src/api.rs and reads.rs write them (W1.3).
 */
import { describe, expect, test } from "bun:test"
import { readFileSync } from "node:fs"
import { join } from "node:path"

import {
  JsonError,
  NodeApiError,
  NodeClient,
  contextOfGenesis,
  encodeReceipt,
  encodeTransaction,
  fromHex,
  orderIdText,
  parseJson,
  parseOrderIdText,
  signTransaction,
  toHex,
  transactionId,
} from "../src/index.ts"

const ROOT = join(import.meta.dir, "..", "..", "..")
function vectors(path: string): Map<string, string> {
  const out = new Map<string, string>()
  for (const line of readFileSync(join(ROOT, path), "utf8").split("\n")) {
    const [name, hex] = line.split(" ")
    if (name && hex !== undefined && !name.startsWith("#")) out.set(name, hex)
  }
  return out
}

describe("exact JSON", () => {
  test("integers above 2^53 stay exact; other numbers are numbers", () => {
    const v = parseJson('{"max": 18446744073709551615, "n": -3, "f": 1.5, "e": 2e3}')
    expect(v).toEqual({ max: 18446744073709551615n, n: -3n, f: 1.5, e: 2000 })
  })

  test("strings, escapes, nesting and literals", () => {
    expect(parseJson(' [ "a\\"b\\\\c\\n\\u00e9", true, false, null, [], {} ] ')).toEqual([
      'a"b\\c\né',
      true,
      false,
      null,
      [],
      {},
    ])
  })

  test("malformed input is refused", () => {
    for (const bad of ["", "{", '{"a" 1}', "[1,]", "01", '"\\x"', "1 2", '"a\nb"', "nul"]) {
      expect(() => parseJson(bad)).toThrow(JsonError)
    }
    expect(() => parseJson("[".repeat(100))).toThrow("nested too deeply")
  })
})

describe("a chain's context from its genesis", () => {
  test("chain ID and version, at versions 0, 1 and 2", () => {
    for (const [file, prefix, version] of [
      ["crates/testkit/tests/vectors/v0.txt", "", 0],
      ["crates/testkit/tests/vectors/v2.txt", "", 2],
      ["crates/orderbook/tests/vectors/orderbook.txt", "ob_", 1],
    ] as const) {
      const v = vectors(file)
      const name = prefix ? `${prefix}genesis_config_v1` : "genesis_config"
      const chain = prefix ? `${prefix}chain_id_v1` : "chain_id"
      const ctx = contextOfGenesis(fromHex(v.get(name) as string))
      expect(toHex(ctx.chainId)).toBe(v.get(chain) as string)
      expect(ctx.version).toBe(version)
    }
  })
})

/** A fake node: answers by path, records requests. */
function fake(answers: Record<string, [number, string]>) {
  const seen: { url: string; method: string; body: string | null }[] = []
  const fetcher = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input)
    seen.push({ url, method: init?.method ?? "GET", body: (init?.body as string) ?? null })
    const path = url.replace("http://node", "")
    const answer = answers[path]
    if (!answer) return new Response('{"error":"not here"}', { status: 404 })
    return new Response(answer[1], { status: answer[0] })
  }) as typeof fetch
  return { client: new NodeClient({ baseUrl: "http://node/", fetch: fetcher }), seen }
}

const STAMP = '"height": 12, "state_root": "ab", "certified": 10'
const A = "0a".repeat(32)

describe("NodeClient", () => {
  test("status", async () => {
    const { client } = fake({
      "/status": [
        200,
        `{"started": true, "view": 41, "next_leader": null, "committed": 40, "committed_id": "00",
          "applied": 40, "state_root": null, "last_voted": 41, "locked_view": 40, "replayed": 0,
          "checkpoint": 0, "peers_connected": 3, "halted": false, "journal_failed": false,
          "mempool": {"txs": 0, "bytes": 0}, "txs_committed": 7, "certified": 40, "state_certs": 4,
          "synced_from": 0, "epoch": 0, "follower": false, "proposals_sent": 10}`,
      ],
    })
    expect(await client.status()).toEqual({
      started: true,
      view: 41n,
      committed: 40n,
      applied: 40n,
      certified: 40n,
      epoch: 0n,
      halted: false,
      follower: false,
      peersConnected: 3,
      nextLeader: null,
    })
  })

  test("markets, book and trades, with amounts beyond 2^53", async () => {
    const big = "18446744073709551615"
    const { client, seen } = fake({
      "/markets": [
        200,
        `{"assets": [{"id": 0, "symbol": "BTC", "decimals": 8}], "markets": [{"id": 0, "base": 0,
          "quote": 1, "lot_size": 10000, "tick_value": 1, "min_lots": 1, "maker_fee_bps": 10,
          "taker_fee_bps": 20}], ${STAMP}}`,
      ],
      "/book/0?depth=5": [200, `{"market": 0, "bids": [[${big}, 2]], "asks": [], ${STAMP}}`],
      "/trades/0?after=1.0.0.0&limit=2": [
        200,
        `{"trades": [{"cursor": "1.2.0.1", "market": 0, "taker": "${A}", "taker_side": "bid",
          "maker": "${A}", "maker_order": "1.0.1", "price": 6510000, "size": 1, "taker_fee": 20,
          "maker_fee": 6510, "time": null}], "next": "1.2.0.1", "truncated": false, "market": 0,
          ${STAMP}}`,
      ],
    })
    const markets = await client.markets()
    expect(markets.markets[0]?.lotSize).toBe(10_000n)
    expect(markets.height).toBe(12n)
    const book = await client.book(0, 5)
    expect(book.bids).toEqual([{ price: 18446744073709551615n, lots: 2n }])
    const page = await client.trades(0, { after: "1.0.0.0", limit: 2 })
    expect(page.trades[0]?.makerOrder).toEqual({ height: 1n, txIndex: 0, actionIndex: 1 })
    expect(page.next).toBe("1.2.0.1")
    expect(seen.map((s) => s.url)).toEqual([
      "http://node/markets",
      "http://node/book/0?depth=5",
      "http://node/trades/0?after=1.0.0.0&limit=2",
    ])
  })

  test("an account, its orders and an order that does not rest", async () => {
    const { client } = fake({
      [`/account/${A}`]: [
        200,
        `{"account": "${A}", "nonce": 3, "open_orders": 1, "balances": [{"asset": 0,
          "available": 970000, "locked": 0}], ${STAMP}}`,
      ],
      [`/account/${A}/orders?after=1.0.0&limit=1`]: [
        200,
        `{"account": "${A}", "orders": [{"order": "1.0.1", "market": 0, "side": "ask", "owner":
          "${A}", "price": 6510000, "remaining": 1}], "next": "1.0.1", ${STAMP}}`,
      ],
      "/order/1/0/0": [404, `{"order": "1.0.0", "status": "not resting", ${STAMP}}`],
    })
    expect((await client.account(fromHex(A))).nonce).toBe(3n)
    const orders = await client.accountOrders(A, {
      after: { height: 1n, txIndex: 0, actionIndex: 0 },
      limit: 1,
    })
    expect(orders.orders[0]?.side).toBe("ask")
    expect(orders.next).toEqual({ height: 1n, txIndex: 0, actionIndex: 1 })
    expect(await client.order({ height: 1n, txIndex: 0, actionIndex: 0 })).toBeUndefined()
  })

  test("submit and look up: the receipt comes from its bytes", async () => {
    const ctx = { chainId: new Uint8Array(32).fill(1), version: 2 }
    const tx = signTransaction(ctx, new Uint8Array(32).fill(7), 0n, new Uint8Array([0, 0, 0, 0]))
    const id = toHex(transactionId(ctx, tx))
    const receipt = encodeReceipt({
      kind: "applied",
      results: [{ kind: "rejected", reason: "would-take" }],
    })
    const { client, seen } = fake({
      "/tx": [200, `{"id": "${id}", "status": "admitted"}`],
      [`/tx/${id}`]: [
        200,
        `{"id": "${id}", "status": "committed", "height": 9, "time": 1795400000000,
          "receipt": {"kind": "applied", "bytes": "${toHex(receipt)}", "actions": []}}`,
      ],
    })
    expect(await client.submit(tx)).toEqual({ id, status: "admitted" })
    expect(seen[0]?.method).toBe("POST")
    expect(JSON.parse(seen[0]?.body ?? "")).toEqual({ tx: toHex(encodeTransaction(tx)) })
    expect(await client.transaction(id)).toEqual({
      status: "committed",
      height: 9n,
      time: 1795400000000n,
      receipt: { kind: "applied", results: [{ kind: "rejected", reason: "would-take" }] },
    })
    expect(await client.transaction("ff".repeat(32))).toEqual({ status: "unknown" })
  })

  test("W4 (D-214): agents in an account, an agent's proof, and an entry submitted and looked up", async () => {
    const K = "0b".repeat(32)
    const { client, seen } = fake({
      [`/account/${A}`]: [
        200,
        `{"account": "${A}", "nonce": 2, "open_orders": 0, "balances": [], "agents": [{"key": "${K}",
          "name": "Laptop", "approval": 0, "expires_at": 1766592000000, "nonce": 3}], ${STAMP}}`,
      ],
      [`/proof/agent/${A}/${K}`]: [
        200,
        `{"key": "05", "element": null, "proof": "0000000000", "account": "${A}", "agent": "${K}",
          "record": {"approval": 4, "expires_at": 1766592000000, "nonce": 2, "name": "Phone"},
          "height": 10, "block_id": "09", "epoch": 0, "root": "00", "certificate": "aa"}`,
      ],
      "/entry": [200, `{"id": "${"cc".repeat(32)}", "status": "known"}`],
      [`/tx/${"cc".repeat(32)}`]: [
        200,
        `{"id": "${"cc".repeat(32)}", "status": "committed", "height": 9, "time": 1,
          "receipt": {"kind": "wallet", "bytes": "0700", "outcome": "approved"}}`,
      ],
    })
    expect((await client.account(A)).agents).toEqual([
      { key: K, name: "Laptop", approval: 0n, expiresAt: 1766592000000n, nonce: 3n },
    ])
    const proof = await client.agentProof(A, K)
    expect([proof.record, proof.agent, proof.height]).toEqual([
      { approval: 4n, expiresAt: 1766592000000n, nonce: 2n, name: "Phone" },
      K,
      10n,
    ])
    expect(await client.submitEntry(new Uint8Array([2, 1, 2]))).toEqual({
      id: "cc".repeat(32),
      status: "known",
    })
    expect(seen.at(-1)?.url).toBe("http://node/entry")
    expect(JSON.parse(seen.at(-1)?.body ?? "")).toEqual({ entry: "020102" })
    expect((await client.transaction("cc".repeat(32))).status).toBe("committed")
    expect(await client.transaction("cc".repeat(32))).toMatchObject({
      receipt: { kind: "wallet", outcome: "approved" },
    })
  })

  test("errors carry the node's message and status; wrong shapes are refused", async () => {
    const { client } = fake({
      "/tx": [400, '{"error": "stale nonce"}'],
      "/status": [200, '{"started": "yes"}'],
      "/markets": [502, "<html>bad gateway</html>"],
    })
    const tx = signTransaction(
      { chainId: new Uint8Array(32), version: 2 },
      new Uint8Array(32).fill(7),
      0n,
      new Uint8Array(4)
    )
    const refused = client.submit(tx)
    await expect(refused).rejects.toThrow("stale nonce")
    await expect(refused).rejects.toBeInstanceOf(NodeApiError)
    await expect(client.status()).rejects.toThrow("started is not a boolean")
    await expect(client.markets()).rejects.toThrow("502 with a body that is not JSON")
    await expect(client.account("xyz")).rejects.toThrow("expected 32 bytes")
    const { client: wide } = fake({
      "/markets": [
        200,
        `{"assets": [{"id": 4294967296, "symbol": "X", "decimals": 0}], "markets": [], ${STAMP}}`,
      ],
    })
    await expect(wide.markets()).rejects.toThrow("id is not a u32")
  })

  test("order IDs as text", () => {
    const id = { height: 12345678901234n, txIndex: 3, actionIndex: 1 }
    expect(parseOrderIdText(orderIdText(id))).toEqual(id)
    expect(() => parseOrderIdText("1.2")).toThrow("not an order ID")
  })
})
