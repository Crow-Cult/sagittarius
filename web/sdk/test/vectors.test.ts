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
  AGENT_LIFETIME_MS,
  agentElement,
  agentKey,
  agentPreimage,
  agentTransactionEntry,
  agentTransactionId,
  decodeAgentTransactionEntry,
  decodeWalletActionEntry,
  eip712Digest,
  eip712DomainSeparator,
  eip712TypeString,
  ethereumSignature,
  recoverEthereumAddress,
  signAgentTransaction,
  solanaMessage,
  solanaText,
  verifyAgentTransaction,
  verifyWalletAction,
  walletAccountId,
  walletActionEntry,
  walletActionId,
  type WalletOp,
  COMMITMENT_LTHASH,
  COMMITMENT_TREE,
  CertificateError,
  LightClient,
  ProofError,
  type Verdict,
  balanceKey,
  decodeExact,
  decodeStateProof,
  elementKey,
  nonceKey,
  orderKey,
  parseGenesis,
  readStateCertificate,
  setHash,
  stateStatement,
  treeLeaf,
  treePath,
  treeRoot,
  validatorSet,
  verdictOf,
  verifyCertificate,
  verifyStatement,
  verifyStateProof,
  writeStateCertificate,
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
const V3 = load("crates/testkit/tests/vectors/v3.txt")
const CV2 = load("crates/orderbook/tests/vectors/commitment_v2.txt")
const ZIP = load("crates/crypto/tests/vectors/zip215.txt")
const W = load("crates/orderbook/tests/vectors/wallets.txt")

const covered = {
  v0: new Set<string>(),
  v2: new Set<string>(),
  ob: new Set<string>(),
  v3: new Set<string>(),
  cv2: new Set<string>(),
  zip: new Set<string>(),
  w: new Set<string>(),
}

function vector(file: keyof typeof covered, name: string): string {
  const table = { v0: V0, v2: V2, ob: OB, v3: V3, cv2: CV2, zip: ZIP, w: W }[file]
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
    expect(() => decodeReceipt(new Uint8Array([10]))).toThrow("receipt tag 10")
    // W4: receipts 6 and 7 carry a code from a closed list (7's grew in M9).
    expect(() => decodeReceipt(new Uint8Array([6, 4]))).toThrow("agent refusal")
    expect(() => decodeReceipt(new Uint8Array([7, 11]))).toThrow("wallet outcome")
    expect(() => decodeBody(fromHex("00000001" + "06"))).toThrow("action tag 6")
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

describe("the light client's encodings (M8, E8.5)", () => {
  test("ZIP-215: the SDK's verdict on every case is the node's (D-137)", () => {
    let n = 0
    while (ZIP.has(`zip215_${String(n).padStart(2, "0")}_key`)) {
      const at = `zip215_${String(n).padStart(2, "0")}`
      const message = digest("transaction-signature", fromHex(vector("zip", `${at}_statement`)))
      const verdict = verdictOf(
        fromHex(vector("zip", `${at}_key`)),
        message,
        fromHex(vector("zip", `${at}_signature`))
      )
      expect({ at, verdict }).toEqual({ at, verdict: Number(BigInt(`0x${vector("zip", `${at}_verdict`)}`)) as Verdict })
      n++
    }
    expect(n).toBeGreaterThan(60)
  })

  test("version 0: a state statement and a certificate of the genesis set", () => {
    const genesis = parseGenesis(fromHex(vector("v0", "genesis_config")))
    const set = validatorSet(0n, genesis.validators)
    const cert = decodeExact(fromHex(vector("v0", "state_certificate")), (r) =>
      readStateCertificate(r, undefined)
    )
    same("v0", "state_certificate", encode((w) => writeStateCertificate(w, cert)))
    const claim = verifyCertificate(genesis.context, set, cert)
    same("v0", "state_statement", stateStatement(genesis.context, 0n, claim))
    same("v0", "state_digest", digest("state-signature", stateStatement(genesis.context, 0n, claim)))
    // One changed signature byte, or a quorum short, is refused.
    const signatures = cert.signatures.map((s) => s.slice())
    const first = signatures[0] as Uint8Array
    first[0] = (first[0] as number) ^ 1
    expect(() => verifyCertificate(genesis.context, set, { ...cert, signatures })).toThrow(CertificateError)
    expect(() =>
      verifyCertificate(genesis.context, set, { ...cert, signers: 1n, signatures: cert.signatures.slice(0, 1) })
    ).toThrow(/needed/)
  })

  test("version 2: the boundary certificate and the link it makes prove epoch 1's set", async () => {
    const config = fromHex(vector("v2", "genesis_config"))
    const genesis = parseGenesis(config)
    same("v2", "chain_id", genesis.context.chainId)
    expect(genesis.epochLength).toBe(1000n)
    const set = validatorSet(0n, genesis.validators)
    for (const height of [990n, 1000n] as const) {
      const claim = {
        height,
        blockId: fromHex(vector("v2", "block1_id")),
        commitment: COMMITMENT_LTHASH,
        stateRoot: new Uint8Array(32).fill(0x33),
        nextSetHash: height === 1000n ? setHash(1n, genesis.validators) : undefined,
      }
      same("v2", `state_statement_${height}`, stateStatement(genesis.context, 0n, claim))
    }
    const cert = decodeExact(fromHex(vector("v2", "boundary_certificate_1000")), (r) =>
      readStateCertificate(r, 1000n)
    )
    same("v2", "boundary_certificate_1000", encode((w) => writeStateCertificate(w, cert)))
    verifyCertificate(genesis.context, set, cert)
    const client = await LightClient.open(config, { chainId: toHex(genesis.context.chainId) })
    const next = client.acceptLink(0n, fromHex(vector("v2", "epoch_link_0")))
    expect(next.epoch).toBe(1n)
    expect(client.epoch).toBe(1n)
    expect(next.entries.map((e) => toHex(e.id))).toEqual(genesis.validators.map((e) => toHex(e.id)))
  })

  test("version 3: the genesis, commitment 2 statements and certificate (D-203)", () => {
    const genesis = parseGenesis(fromHex(vector("v3", "genesis_config")))
    same("v3", "chain_id", genesis.context.chainId)
    same("v3", "context", encode((w) => w.raw(genesis.context.chainId).u16(genesis.context.version)))
    expect(genesis.exchange?.assets.map((a) => a.symbol)).toEqual(["BTC", "USDC"])
    for (const height of [990n, 1000n] as const) {
      same(
        "v3",
        `tree_statement_${height}`,
        stateStatement(genesis.context, 0n, {
          height,
          blockId: new Uint8Array(32).fill(0x44),
          commitment: COMMITMENT_TREE,
          stateRoot: new Uint8Array(32).fill(0x55),
          nextSetHash: height === 1000n ? setHash(1n, genesis.validators) : undefined,
        })
      )
    }
    const cert = decodeExact(fromHex(vector("v3", "tree_certificate_1000")), (r) =>
      readStateCertificate(r, genesis.epochLength)
    )
    same("v3", "tree_certificate_1000", encode((w) => writeStateCertificate(w, cert)))
    const claim = verifyCertificate(genesis.context, validatorSet(0n, genesis.validators), cert)
    expect(claim.commitment).toBe(COMMITMENT_TREE)
    // Version 2 does not certify commitment 2.
    expect(() =>
      verifyCertificate({ ...genesis.context, version: 2 }, validatorSet(0n, genesis.validators), cert)
    ).toThrow(/commitment 2/)
  })

  test("commitment version 2: keys, paths, leaves and roots (D-202)", () => {
    const a = new Uint8Array(32).fill(0x0a)
    const b = new Uint8Array(32).fill(0x0b)
    const nonce = (who: Uint8Array, n: bigint) => encode((w) => w.u8(1).raw(who).u64(n))
    const balance = (who: Uint8Array, asset: number, available: bigint, locked: bigint) =>
      encode((w) => w.u8(2).raw(who).u32(asset).u64(available).u64(locked))
    const supply = (asset: number, amount: bigint) => encode((w) => w.u8(3).u32(asset).u64(amount))
    const order = (
      market: number,
      id: OrderId,
      owner: Uint8Array,
      side: number,
      price: bigint,
      remaining: bigint
    ) =>
      encode((w) => {
        w.u8(4).u32(market).u64(id.height).u32(id.txIndex).u16(id.actionIndex)
        w.raw(owner).u8(side).u64(price).u64(remaining)
      })
    const id = (height: bigint, txIndex: number, actionIndex: number): OrderId => ({
      height,
      txIndex,
      actionIndex,
    })
    const examples: Record<string, Uint8Array> = {
      nonce: nonce(a, 1n),
      balance: balance(a, 0, 970_000n, 0n),
      supply: supply(0, 1_000_000n),
      order: order(0, id(1n, 2, 0), b, 0, 6_520_000n, 1n),
    }
    same("cv2", "cv2_empty_root", treeRoot([]))
    for (const [kind, element] of Object.entries(examples)) {
      const key = elementKey(element) as Uint8Array
      same("cv2", `cv2_key_${kind}`, key)
      same("cv2", `cv2_path_${kind}`, treePath(key))
      same("cv2", `cv2_leaf_${kind}`, treeLeaf(treePath(key), element))
    }
    expect(toHex(nonceKey(a))).toBe(vector("cv2", "cv2_key_nonce"))
    expect(toHex(balanceKey(a, 0))).toBe(vector("cv2", "cv2_key_balance"))
    expect(toHex(orderKey(0, id(1n, 2, 0)))).toBe(vector("cv2", "cv2_key_order"))
    same("cv2", "cv2_root_single", treeRoot([examples.nonce as Uint8Array]))

    // The 13-bit shared prefix: the first pair of the first 300 accounts.
    const numbered = (i: number) => encode((w) => w.raw(new Uint8Array(28)).u32(i))
    const paths = Array.from({ length: 300 }, (_, i) => treePath(balanceKey(numbered(i), 1)))
    const shared = (x: Uint8Array, y: Uint8Array) => {
      let n = 0
      while (n < 256 && ((x[n >> 3] as number) >> (7 - (n & 7))) % 2 === ((y[n >> 3] as number) >> (7 - (n & 7))) % 2) n++
      return n
    }
    let best = [0, 0, 0]
    for (let i = 0; i < 300; i++)
      for (let j = i + 1; j < 300; j++) {
        const n = shared(paths[i] as Uint8Array, paths[j] as Uint8Array)
        if (n > (best[0] as number)) best = [n, i, j]
      }
    same("cv2", "cv2_deep_prefix", encode((w) => w.u16(best[0] as number)))
    const deepA = balance(numbered(best[1] as number), 1, 250_000_000n, 0n)

    const state = decodeExact(fromHex(vector("cv2", "cv2_state")), (r) => r.seq(64, (e) => e.bytesField(128)))
    expect(state.length).toBe(11)
    const root = treeRoot(state)
    same("cv2", "cv2_root", root)
    same("cv2", "cv2_state", encode((w) => w.seq(state, (x, e) => x.bytes(e))))

    // Proofs: presence, absence, and three that must fail.
    const check = (name: string) => {
      const key = fromHex(vector("cv2", `cv2_${name}_key`))
      const proof = decodeStateProof(fromHex(vector("cv2", `cv2_${name}_proof`)))
      return () => verifyStateProof(root, key, proof)
    }
    expect(toHex(check("member_order")() as Uint8Array)).toBe(toHex(examples.order as Uint8Array))
    expect(toHex(check("member_deep")() as Uint8Array)).toBe(toHex(deepA))
    expect(check("absent_empty")()).toBeUndefined()
    expect(check("absent_leaf")()).toBeUndefined()
    expect(check("invalid_sibling")).toThrow(/root/)
    expect(check("invalid_value")).toThrow(/root/)
    expect(check("invalid_off_path")).toThrow(/path/)
    // A proof against another root fails, and decoding bounds hold.
    expect(() =>
      verifyStateProof(new Uint8Array(32), fromHex(vector("cv2", "cv2_member_order_key")), decodeStateProof(fromHex(vector("cv2", "cv2_member_order_proof"))))
    ).toThrow(ProofError)
    expect(() => decodeStateProof(encode((w) => w.seq(Array(257).fill(new Uint8Array(32)), (x, s) => x.raw(s)).u8(0)))).toThrow(/257/)
    expect(() => decodeStateProof(encode((w) => w.u32(0).u8(1).bytes(new Uint8Array(129))))).toThrow(/129/)

    const after = state.filter(
      (e) => toHex(e) !== toHex(balance(a, 0, 970_000n, 0n)) && toHex(e) !== toHex(examples.order as Uint8Array)
    )
    after.push(balance(a, 0, 960_000n, 10_000n), order(0, id(2n, 0, 0), a, 1, 6_530_000n, 1n))
    same("cv2", "cv2_root_after", treeRoot(after))

    // The version 2 statement a validator signs on protocol version 3.
    const statement = stateStatement(
      { chainId: new Uint8Array(32).fill(0x33), version: 3 },
      0n,
      {
        height: 10n,
        blockId: new Uint8Array(32).fill(0x44),
        commitment: COMMITMENT_TREE,
        stateRoot: root,
        nextSetHash: undefined,
      }
    )
    same("cv2", "cv2_statement", statement)
    same("cv2", "cv2_statement_digest", digest("state-signature", statement))
    const signed = fromHex(vector("cv2", "cv2_statement_signature"))
    expect(toHex(signed.slice(0, 32))).toBe(toHex(publicKeyOf(seed(1))))
    expect(verifyStatement(signed.slice(0, 32), "state-signature", statement, signed.slice(32))).toBe(true)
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
      ...["state_vote", "msg_state_vote", "msg_snapshot_request", "msg_snapshot_response_none"],
    ].map((n) => [n, "consensus, networking, storage or state votes: validators only"])
  ),
  v2: Object.fromEntries(
    [
      ...["genesis_header", "genesis_id", "payload", "payload_hash"],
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
      ...["msg_new_view_epoch_start", "msg_state_vote_990", "msg_state_vote_1000"],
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
  v3: Object.fromEntries(
    ["msg_tree_vote_990", "msg_tree_vote_1000", "msg_snapshot_response_v3"].map((n) => [
      n,
      "state votes and checkpoint sync: validators only",
    ])
  ),
  cv2: {},
  zip: {},
  w: {},
}
// The toy key-value application's body and applied receipt, and its signed
// transaction: the web app is for the exchange.
for (const n of ["exec_body", "exec_tx", "exec_receipt_applied"]) {
  NOT_FOR_CLIENTS.v0[n] = "the toy key-value application"
}

describe("wallet accounts and agents (W4, D-212)", () => {
  const ctx: ProtocolContext = { chainId: new Uint8Array(32).fill(0x44), version: 4 }
  const agent = publicKeyOf(seed(0x31))
  const solana = publicKeyOf(seed(0x21))
  const eth = fromHex(vector("w", "eth.address"))
  const approve = (name: string): WalletOp => ({ kind: "approve", agent, name })
  const revoke: WalletOp = { kind: "revoke", agent }
  const utf8 = new TextEncoder()

  test("the context and both wallets' accounts, never key accounts", () => {
    same("w", "context", encode((w) => w.raw(ctx.chainId).u16(4)))
    same("w", "agent.key", agent)
    same("w", "sol.address", solana)
    same("w", "eth.account", walletAccountId({ scheme: "ethereum", address: eth }))
    same("w", "sol.account", walletAccountId({ scheme: "solana", address: solana }))
    same("w", "sol.key_account", accountId(solana))
  })

  test("Ethereum: the typed data, its digests, the signed entries and their IDs", () => {
    same("w", "eip712.domain_type", utf8.encode(eip712TypeString("EIP712Domain")))
    same("w", "eip712.approve_type", utf8.encode(eip712TypeString("ApproveAgent")))
    same("w", "eip712.revoke_type", utf8.encode(eip712TypeString("RevokeAgent")))
    same("w", "eip712.domain_separator", eip712DomainSeparator())
    same("w", "eth.approve.digest", eip712Digest(ctx, 0n, approve("Laptop")))
    same("w", "eth.revoke.digest", eip712Digest(ctx, 1n, revoke))
    for (const [entry, id, digestName] of [
      ["eth.approve.entry", "eth.approve.id", "eth.approve.digest"],
      ["eth.revoke.entry", "eth.revoke.id", "eth.revoke.digest"],
    ] as const) {
      const bytes = fromHex(vector("w", entry))
      const action = decodeWalletActionEntry(bytes)
      expect(toHex(walletActionEntry(action))).toBe(toHex(bytes))
      if (entry === "eth.approve.entry") same("w", "eth.approve.action", bytes.subarray(1))
      expect(verifyWalletAction(ctx, action)).toBe(true)
      same("w", id, walletActionId(ctx, action))
      const signature = action.proof.signature
      expect(toHex(recoverEthereumAddress(fromHex(vector("w", digestName)), signature)!)).toBe(toHex(eth))
    }
  })

  test("Solana: the canonical texts, the off-chain envelope, both formats", () => {
    same("w", "sol.approve.text", utf8.encode(solanaText(ctx, 0n, approve("Phone 2"))))
    same("w", "sol.revoke.text", utf8.encode(solanaText(ctx, 1n, revoke)))
    same("w", "sol.approve.envelope", solanaMessage(ctx, solana, 0n, approve("Phone 2"), "offchain-v1"))
    for (const name of ["sol.approve.ocms.entry", "sol.approve.raw.entry", "sol.revoke.ocms.entry"]) {
      const bytes = fromHex(vector("w", name))
      const action = decodeWalletActionEntry(bytes)
      expect(toHex(walletActionEntry(action))).toBe(toHex(bytes))
      expect({ name, verified: verifyWalletAction(ctx, action) }).toEqual({ name, verified: true })
    }
    const ocms = decodeWalletActionEntry(fromHex(vector("w", "sol.approve.ocms.entry")))
    same("w", "sol.approve.id", walletActionId(ctx, ocms))
  })

  test("the agent's transaction, signed here byte for byte, and its record in the tree", () => {
    const body = fromHex(vector("w", "agent_tx.body"))
    expect(decodeBody(body)).toEqual([place("bid", 6_400_000n, 2n, "gtc")])
    const account = walletAccountId({ scheme: "ethereum", address: eth })
    const tx = signAgentTransaction(ctx, seed(0x31), account, 0n, 0n, body)
    same("w", "agent_tx.entry", agentTransactionEntry(tx))
    same("w", "agent_tx.preimage", agentPreimage(ctx, account, agent, 0n, 0n, body))
    same("w", "agent_tx.id", agentTransactionId(ctx, tx))
    expect(verifyAgentTransaction(ctx, decodeAgentTransactionEntry(fromHex(vector("w", "agent_tx.entry"))))).toBe(true)
    // Validly signed, though execution refuses them (another approval; a transfer).
    for (const name of ["refused.agent_tx.other_approval", "refused.agent_tx.transfer"]) {
      expect(verifyAgentTransaction(ctx, decodeAgentTransactionEntry(fromHex(vector("w", name))))).toBe(true)
    }
    const record = { approval: 0n, expiresAt: 1_764_000_000_000n + AGENT_LIFETIME_MS, nonce: 1n, name: "Laptop" }
    const element = agentElement(account, agent, record)
    same("w", "agent.record", element)
    same("w", "agent.key_v2", agentKey(account, agent))
    expect(toHex(elementKey(element)!)).toBe(vector("w", "agent.key_v2"))
    const path = treePath(agentKey(account, agent))
    same("w", "agent.path", path)
    same("w", "agent.leaf", treeLeaf(path, element))
  })

  test("the new receipts", () => {
    for (const [name, receipt] of [
      ["receipt.not_permitted", { kind: "agent-refused", refusal: "not-permitted" }],
      ["receipt.approved", { kind: "wallet", outcome: "approved" }],
      ["receipt.too_many_agents", { kind: "wallet", outcome: "too-many-agents" }],
    ] as const) {
      same("w", name, encodeReceipt(receipt))
      expect(decodeReceipt(fromHex(vector("w", name)))).toEqual(receipt)
    }
  })

  test("forgeries are refused: a high s, another chain or address, a raw text as the envelope, a forged name", () => {
    for (const name of [
      "forged.eth.high_s",
      "forged.eth.other_chain",
      "forged.eth.other_address",
      "forged.sol.raw_as_envelope",
    ]) {
      const action = decodeWalletActionEntry(fromHex(vector("w", name)))
      expect({ name, verified: verifyWalletAction(ctx, action) }).toEqual({ name, verified: false })
    }
    expect(() => decodeWalletActionEntry(fromHex(vector("w", "forged.name_newline")))).toThrow()
  })

  test("EIP-712's published example recovers its signer; its twins do not", () => {
    // EIP-712's Mail example, signed by keccak256("cow") = 0xCD2a…D826.
    const digestOf = fromHex("be609aee343fb3c4b28e1df9e632fca64fcfaede20f02e86244efddf30957bd2")
    const rs = "4355c47d63924e8a72e509b65029052eb6c299d53a04e167c5775fd466751c9d07299936d304c153f6443dfa05f40ff007d72911b6f72307f996231605b91562"
    const cow = "cd2a3d9f938e13cd947ec05abc7fe734df8dd826"
    expect(toHex(recoverEthereumAddress(digestOf, ethereumSignature(`0x${rs}1c`))!)).toBe(cow)
    // A wallet answering v as 0/1 is normalized to 27/28.
    expect(toHex(recoverEthereumAddress(digestOf, ethereumSignature(`0x${rs}01`))!)).toBe(cow)
    expect(toHex(recoverEthereumAddress(digestOf, ethereumSignature(`0x${rs}1b`)) ?? new Uint8Array())).not.toBe(cow)
    expect(recoverEthereumAddress(digestOf, fromHex(`${rs}1d`))).toBeUndefined()
    // n − s: the malleable twin.
    const n = 0xfffffffffffffffffffffffffffffffebaaedce6af48a03bbfd25e8cd0364141n
    const s = BigInt(`0x${rs.slice(64)}`)
    const twin = `${rs.slice(0, 64)}${(n - s).toString(16).padStart(64, "0")}1b`
    expect(recoverEthereumAddress(digestOf, fromHex(twin))).toBeUndefined()
  })
})

test("every vector is covered or listed with a reason", () => {
  for (const [file, table] of [
    ["v0", V0],
    ["v2", V2],
    ["ob", OB],
    ["v3", V3],
    ["cv2", CV2],
    ["zip", ZIP],
    ["w", W],
  ] as const) {
    const unaccounted = [...table.keys()].filter(
      (n) => !covered[file].has(n) && NOT_FOR_CLIENTS[file][n] === undefined
    )
    expect({ file, unaccounted }).toEqual({ file, unaccounted: [] })
    const stale = Object.keys(NOT_FOR_CLIENTS[file]).filter((n) => !table.has(n))
    expect({ file, stale }).toEqual({ file, stale: [] })
  }
})
