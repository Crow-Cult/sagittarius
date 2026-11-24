/**
 * D-192: the SDK reproduces, bit for bit, every golden vector a client
 * needs, from the same inputs as tools/vectors/gen.py, and decodes each back
 * to the same value. Every other entry is listed with why a client does not
 * need it, so a new vector in any file fails here until it is decided.
 */
import { describe, expect, test } from "bun:test"
import { readFileSync } from "node:fs"
import { join } from "node:path"

import {
  type Action,
  type ActionResult,
  type OrderId,
  type ProtocolContext,
  Reader,
  Writer,
  accountId,
  decodeBody,
  decodeReceipt,
  decodeTransaction,
  digest,
  encode,
  encodeBody,
  encodeReceipt,
  encodeTransaction,
  fromHex,
  publicKeyOf,
  readActionResult,
  readAsset,
  readMarket,
  signTransaction,
  toHex,
  transactionEntry,
  transactionId,
  verifyTransaction,
  writeActionResult,
  writeAsset,
  writeMarket,
} from "../src/index.ts"

const ROOT = join(import.meta.dir, "..", "..", "..")

function load(path: string): Map<string, string> {
  const out = new Map<string, string>()
  for (const line of readFileSync(join(ROOT, path), "utf8").split("\n")) {
    if (!line || line.startsWith("#")) continue
    const [name, hex] = line.split(" ")
    if (name && hex !== undefined) out.set(name, hex)
  }
  return out
}

const V0 = load("crates/testkit/tests/vectors/v0.txt")
const V2 = load("crates/testkit/tests/vectors/v2.txt")
const OB = load("crates/orderbook/tests/vectors/orderbook.txt")

const covered = { v0: new Set<string>(), v2: new Set<string>(), ob: new Set<string>() }

function vector(file: keyof typeof covered, name: string): string {
  const table = { v0: V0, v2: V2, ob: OB }[file]
  const hex = table.get(name)
  if (hex === undefined) throw new Error(`no vector ${name} in ${file}`)
  covered[file].add(name)
  return hex
}

function same(file: keyof typeof covered, name: string, bytes: Uint8Array): void {
  expect(toHex(bytes)).toBe(vector(file, name))
}

/** gen.py's keypair(seed): the RFC 8032 seed of 32 equal bytes. */
const seed = (byte: number) => new Uint8Array(32).fill(byte)
const hello = new TextEncoder().encode("hello")
const place = (
  side: "bid" | "ask",
  price: bigint,
  size: bigint,
  tif: "gtc" | "ioc" | "post-only"
): Action => ({ kind: "place", market: 0, side, price, size, tif })

function context(file: "v0" | "v2", version: number): ProtocolContext {
  return { chainId: fromHex(vector(file, "chain_id")), version }
}

describe("protocol version 0", () => {
  test("chain ID and context", () => {
    same("v0", "chain_id", digest("protocol-config", fromHex(vector("v0", "genesis_config"))))
    const ctx = context("v0", 0)
    same(
      "v0",
      "context",
      encode((w) => w.raw(ctx.chainId).u16(ctx.version))
    )
  })

  test("a signed transaction, its ID and its sender's account", () => {
    const ctx = context("v0", 0)
    const tx = signTransaction(ctx, seed(9), 1n, hello)
    same("v0", "tx", encodeTransaction(tx))
    same("v0", "tx_id", transactionId(ctx, tx))
    same("v0", "tx_account_id", accountId(publicKeyOf(seed(9))))
    const back = decodeTransaction(fromHex(vector("v0", "tx")))
    expect(toHex(encodeTransaction(back))).toBe(vector("v0", "tx"))
    expect(verifyTransaction(ctx, back)).toBe(true)
  })

  test("a signature is bound to its context, nonce and body", () => {
    const ctx = context("v0", 0)
    const tx = signTransaction(ctx, seed(9), 1n, hello)
    expect(verifyTransaction({ ...ctx, version: 2 }, tx)).toBe(false)
    expect(verifyTransaction(ctx, { ...tx, nonce: 2n })).toBe(false)
    expect(verifyTransaction(ctx, { ...tx, body: new Uint8Array([1]) })).toBe(false)
    const flipped = tx.signature.slice()
    flipped[0] = (flipped[0] ?? 0) ^ 1
    expect(verifyTransaction(ctx, { ...tx, signature: flipped })).toBe(false)
  })

  test("receipts other than applied share the exchange's tags", () => {
    expect(decodeReceipt(fromHex(vector("v0", "exec_receipt_stale")))).toEqual({
      kind: "stale",
      expected: 2n,
      got: 1n,
    })
    expect(decodeReceipt(fromHex(vector("v0", "exec_receipt_gapped")))).toEqual({
      kind: "gapped",
      expected: 1n,
      got: 5n,
    })
    expect(decodeReceipt(fromHex(vector("v0", "exec_receipt_bad_signature")))).toEqual({
      kind: "bad-signature",
    })
    expect(decodeReceipt(fromHex(vector("v0", "exec_receipt_malformed")))).toEqual({
      kind: "malformed",
    })
    for (const name of [
      "exec_receipt_stale",
      "exec_receipt_gapped",
      "exec_receipt_bad_signature",
      "exec_receipt_malformed",
    ]) {
      same("v0", name, encodeReceipt(decodeReceipt(fromHex(vector("v0", name)))))
    }
  })
})

describe("protocol version 2", () => {
  test("context, transaction and its payload entry", () => {
    const ctx = context("v2", 2)
    same(
      "v2",
      "context",
      encode((w) => w.raw(ctx.chainId).u16(2))
    )
    const tx = signTransaction(ctx, seed(9), 1n, hello)
    same("v2", "tx", encodeTransaction(tx))
    same("v2", "tx_id", transactionId(ctx, tx))
    same("v2", "tx_entry", transactionEntry(tx))
  })

  test("a block's receipts: a gapped transaction and a set change", () => {
    const gapped = decodeReceipt(fromHex(vector("v2", "exec_receipt_block1_tx")))
    expect(gapped).toEqual({ kind: "gapped", expected: 0n, got: 1n })
    same("v2", "exec_receipt_block1_tx", encodeReceipt(gapped))
    const change = decodeReceipt(fromHex(vector("v2", "exec_receipt_block1_set_change")))
    expect(change.kind).toBe("set-change")
    same("v2", "exec_receipt_block1_set_change", encodeReceipt(change))
  })
})

describe("the order book", () => {
  const a = new Uint8Array(32).fill(0x0a)
  const b = new Uint8Array(32).fill(0x0b)
  const id = (height: bigint, txIndex: number, actionIndex: number): OrderId => ({
    height,
    txIndex,
    actionIndex,
  })

  test("assets and the market", () => {
    const btc = { id: 0, symbol: "BTC", decimals: 8 }
    const usdc = { id: 1, symbol: "USDC", decimals: 6 }
    same(
      "ob",
      "ob_asset_btc",
      encode((w) => writeAsset(w, btc))
    )
    same(
      "ob",
      "ob_asset_usdc",
      encode((w) => writeAsset(w, usdc))
    )
    expect(readAsset(new Reader(fromHex(vector("ob", "ob_asset_usdc"))))).toEqual(usdc)
    const market = {
      id: 0,
      base: 0,
      quote: 1,
      lotSize: 10_000n,
      tickValue: 1n,
      minLots: 1n,
      makerFeeBps: 10,
      takerFeeBps: 20,
    }
    same(
      "ob",
      "ob_market",
      encode((w) => writeMarket(w, market))
    )
    expect(readMarket(new Reader(fromHex(vector("ob", "ob_market"))))).toEqual(market)
  })

  test("a body with every kind of action", () => {
    const actions: Action[] = [
      place("ask", 6_500_000n, 2n, "post-only"),
      { kind: "cancel", market: 0, order: id(7n, 3, 1) },
      { kind: "transfer", asset: 1, to: b, amount: 5n },
      { kind: "mint", asset: 0, to: a, amount: 6n },
    ]
    same("ob", "ob_body", encodeBody(actions))
    expect(decodeBody(fromHex(vector("ob", "ob_body")))).toEqual(actions)
    same(
      "ob",
      "ob_scenario_body_a",
      encodeBody([place("ask", 6_500_000n, 2n, "post-only"), place("ask", 6_510_000n, 1n, "gtc")])
    )
    same("ob", "ob_scenario_body_b", encodeBody([place("bid", 6_520_000n, 4n, "gtc")]))
  })

  test("results, with every reason", () => {
    same(
      "ob",
      "ob_result_done",
      encode((w) => writeActionResult(w, { kind: "done" }))
    )
    const reasons = new Reader(fromHex(vector("ob", "ob_result_reasons")))
    const read: ActionResult[] = []
    while (reasons.remaining > 0) read.push(readActionResult(reasons))
    expect(read.map((r) => (r.kind === "rejected" ? r.reason : r.kind))).toEqual([
      "unknown-market",
      "unknown-asset",
      "too-small",
      "overflow",
      "too-many-orders",
      "book-full",
      "would-take",
      "insufficient-balance",
      "unknown-order",
      "not-owner",
      "unauthorized",
      "zero-amount",
    ])
    same(
      "ob",
      "ob_result_reasons",
      encode((w) => read.forEach((r) => writeActionResult(w, r)))
    )
  })

  test("the scenario block's results and B's receipt", () => {
    const fee = (amount: bigint, bps: bigint) => (amount * bps + 9_999n) / 10_000n
    const fills = [
      {
        makerOrder: id(1n, 0, 0),
        maker: a,
        price: 6_500_000n,
        size: 2n,
        takerFee: fee(20_000n, 20n),
        makerFee: fee(13_000_000n, 10n),
      },
      {
        makerOrder: id(1n, 0, 1),
        maker: a,
        price: 6_510_000n,
        size: 1n,
        takerFee: fee(10_000n, 20n),
        makerFee: fee(6_510_000n, 10n),
      },
    ]
    const resultsA: ActionResult[] = [
      { kind: "placed", order: id(1n, 0, 0), filled: 0n, rested: 2n, fills: [], end: "done" },
      { kind: "placed", order: id(1n, 0, 1), filled: 0n, rested: 1n, fills: [], end: "done" },
    ]
    const resultsB: ActionResult[] = [
      { kind: "placed", order: id(1n, 2, 0), filled: 3n, rested: 1n, fills, end: "done" },
    ]
    same(
      "ob",
      "ob_scenario_results",
      encode((w) => w.seq(resultsA, writeActionResult).seq(resultsB, writeActionResult))
    )
    const receipt = { kind: "applied", results: resultsB } as const
    same("ob", "ob_receipt_applied", encodeReceipt(receipt))
    expect(decodeReceipt(fromHex(vector("ob", "ob_receipt_applied")))).toEqual(receipt)
  })

  test("a version 1 exchange chain's ID", () => {
    same(
      "ob",
      "ob_chain_id_v1",
      digest("protocol-config", fromHex(vector("ob", "ob_genesis_config_v1")))
    )
  })
})

describe("one encoding per value", () => {
  test("trailing bytes, unknown tags and oversized lists are refused", () => {
    const tx = fromHex(vector("v0", "tx"))
    expect(() => decodeTransaction(new Uint8Array([...tx, 0]))).toThrow("trailing")
    expect(() => decodeTransaction(tx.slice(0, -1))).toThrow("needs 64 bytes")
    expect(() => decodeReceipt(new Uint8Array([6]))).toThrow("receipt tag 6")
    expect(() => decodeBody(fromHex("00000001" + "04"))).toThrow("action tag 4")
    const seventeen = encode((w) => w.u32(17))
    expect(() => decodeBody(seventeen)).toThrow("at most 16")
    const order = place("bid", 1n, 1n, "gtc")
    expect(encodeBody(Array(16).fill(order)).length).toBeGreaterThan(0)
    expect(() => encodeBody(Array(17).fill(order))).toThrow("at most 16 actions")
    expect(() => new Writer().u64(1n << 64n)).toThrow("is not a u64")
    expect(() =>
      decodeBody(fromHex("0000000100000000000200000000000000010000000000000001" + "00"))
    ).toThrow("side tag 2")
  })
})

// Entries a client does not build or read, and why. Listed by name, so a new
// vector is a decision: cover it above, or say here why not.
const NOT_FOR_CLIENTS: Record<keyof typeof covered, Record<string, string>> = {
  v0: Object.fromEntries(
    [
      ...["genesis_header", "genesis_id", "validator_set_hash", "payload", "payload_hash"],
      ...["block1_header", "block1_id", "block1", "block2_header", "block2_id"],
      ...["vote_statement", "vote_digest", "vote_signature", "vote", "qc1"],
      ...["timeout_statement", "timeout_digest", "timeout", "tc2"],
      ...["proposal_statement", "proposal_digest", "proposal_signature", "proposal", "new_view"],
      ...["sync_request_committed", "sync_request_ancestors", "sync_response"],
      ...["msg_proposal", "msg_vote", "msg_timeout", "msg_timeout_certificate", "msg_new_view"],
      ...["msg_sync_request", "msg_sync_response", "msg_transactions"],
      ...["leader_indices_v1_v32", "leader_among_without_0_v1_v32", "leader_among_1_3_v1_v32"],
      ...["exec_state_root_preimage", "exec_state_root", "exec_state_snapshot", "exec_snapshot"],
      ...["net_prologue", "net_identity_statement", "net_identity"],
      ...["store_manifest", "store_journal_frame"],
      ...["state_statement", "state_digest", "state_vote", "state_certificate"],
      ...["msg_state_vote", "msg_snapshot_request", "msg_snapshot_response_none"],
    ].map((n) => [n, "consensus, networking, storage or state certification: validators only"])
  ),
  v2: Object.fromEntries(
    [
      ...["genesis_config", "genesis_header", "genesis_id", "payload", "payload_hash"],
      ...["block1_header", "block1_id", "block1", "msg_proposal"],
      ...[
        "set_change_statement",
        "set_change_digest",
        "set_change",
        "set_change_entry",
        "msg_set_change",
      ],
      ...[
        "epoch0_record",
        "epoch1_record",
        "epoch_start_cert",
        "epoch1_first_header",
        "epoch1_first_id",
      ],
      ...["msg_new_view_epoch_start", "state_statement_990", "msg_state_vote_990"],
      ...[
        "state_statement_1000",
        "msg_state_vote_1000",
        "boundary_certificate_1000",
        "epoch_link_0",
      ],
      ...["msg_snapshot_request_v2", "msg_sync_response_certified"],
      ...[
        "system_current_element",
        "system_pending_element",
        "exec_state_root_block1",
        "exec_snapshot_block1",
      ],
    ].map((n) => [n, "blocks, epochs, set changes signed by validators, or execution state"])
  ),
  ob: Object.fromEntries(
    [
      ...["ob_element_nonce", "ob_element_balance", "ob_element_supply", "ob_element_order"],
      ...[
        "ob_scenario_state",
        "ob_scenario_accumulator",
        "ob_exchange_genesis",
        "ob_genesis_config_v1",
      ],
    ].map((n) => [n, "state elements, snapshots and genesis: the node's, read through its API"])
  ),
}
// The toy key-value application's body and applied receipt, and its signed
// transaction: the web app is for the exchange.
for (const n of ["exec_body", "exec_tx", "exec_receipt_applied"]) {
  NOT_FOR_CLIENTS.v0[n] = "the toy key-value application"
}

test("every vector is covered or listed with a reason", () => {
  for (const [file, table] of [
    ["v0", V0],
    ["v2", V2],
    ["ob", OB],
  ] as const) {
    const unaccounted = [...table.keys()].filter(
      (n) => !covered[file].has(n) && NOT_FOR_CLIENTS[file][n] === undefined
    )
    expect({ file, unaccounted }).toEqual({ file, unaccounted: [] })
    const stale = Object.keys(NOT_FOR_CLIENTS[file]).filter((n) => !table.has(n))
    expect({ file, stale }).toEqual({ file, stale: [] })
  }
})
