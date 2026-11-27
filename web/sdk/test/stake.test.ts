/**
 * Stake (M9, D-220, D-222): the SDK against the golden vectors
 * `crates/orderbook/tests/vectors/accountability.txt`, the file the node's
 * `orderbook/tests/accountability` checks: the version 5 genesis, a
 * registration, Bond and Unbond as transactions and as wallet actions of
 * both schemes, the receipts, and the stake elements a light client reads.
 */
import { describe, expect, test } from "bun:test"
import { readFileSync } from "node:fs"
import { join } from "node:path"

import {
  type Action,
  type ProtocolContext,
  type WalletOp,
  ENTRY_REGISTRATION,
  decodeBody,
  decodeReceipt,
  decodeRegistrationEntry,
  decodeWalletActionEntry,
  digest,
  eip712Digest,
  eip712Json,
  eip712TypeString,
  elementKey,
  encodeBody,
  encodeReceipt,
  fromHex,
  parseGenesis,
  publicKeyOf,
  readActionResult,
  readStakeElement,
  registrationEntry,
  registrationId,
  registrationStatement,
  setHash,
  signRegistration,
  signTransaction,
  solanaText,
  toHex,
  transactionEntry,
  treeLeaf,
  treePath,
  unbondingKey,
  validatorId,
  validatorKey,
  verifyRegistration,
  verifyWalletAction,
  walletActionEntry,
  Reader,
} from "../src/index.ts"

const ROOT = join(import.meta.dir, "..", "..", "..")
const FILE = "crates/orderbook/tests/vectors/accountability.txt"
const TABLE = new Map<string, string>()
for (const line of readFileSync(join(ROOT, FILE), "utf8").split("\n")) {
  if (!line || line.startsWith("#")) continue
  const [name, hex] = line.split(" ")
  if (name && hex !== undefined) TABLE.set(name, hex)
}
const covered = new Set<string>()

function vector(name: string): string {
  const hex = TABLE.get(name)
  if (hex === undefined) throw new Error(`no vector ${name}`)
  covered.add(name)
  return hex
}

const bytes = (name: string) => fromHex(vector(name))
const same = (name: string, value: Uint8Array) => expect(toHex(value)).toBe(vector(name))
/** gen.py's keypair(seed): the RFC 8032 seed of 32 equal bytes. */
const seed = (byte: number) => new Uint8Array(32).fill(byte)
const utf8 = new TextEncoder()

const genesis = parseGenesis(bytes("genesis_config"))
const ctx: ProtocolContext = genesis.context
const validator = bytes("registration.validator")

describe("stake (D-220, D-222)", () => {
  test("the version 5 genesis: its context and bond section", () => {
    same("chain_id", ctx.chainId)
    same("context", new Uint8Array([...ctx.chainId, 0, 5]))
    const bonding = genesis.exchange?.bonding
    expect(bonding).toBeDefined()
    expect(bonding?.asset).toBe(2)
    expect(bonding?.minBond).toBe(500n)
    expect(bonding?.evidenceWindowMs).toBe(14n * 86_400_000n)
    expect(bonding?.unbondingMs).toBe(15n * 86_400_000n)
    expect(bonding?.validators.map((v) => v.bond)).toEqual([1_000n, 1_000n, 1_000n, 1_000n])
    // The section is the configuration's bytes before the epoch length.
    const config = vector("genesis_config")
    const section = vector("bond_genesis")
    expect(config.slice(-16 - section.length, -16)).toBe(section)
    // Epoch 3's set is the genesis set.
    same("epoch3.set_hash", setHash(3n, genesis.validators))
  })

  test("a registration: its statement, digest, ID and entry, signed here byte for byte", () => {
    const entry = bytes("registration.entry")
    expect(entry[0]).toBe(ENTRY_REGISTRATION)
    const r = decodeRegistrationEntry(entry)
    same("registration.statement", registrationStatement(ctx, r.key, r.operator))
    same("registration.digest", digest("operator-registration", registrationStatement(ctx, r.key, r.operator)))
    same("registration.id", registrationId(ctx, r))
    expect(toHex(validatorId(r.key))).toBe(toHex(validator))
    expect(verifyRegistration(ctx, r)).toBe(true)
    expect(toHex(registrationEntry(signRegistration(ctx, seed(5), r.operator)))).toBe(toHex(entry))
    // A wallet account as operator; and a changed operator, refused.
    expect(verifyRegistration(ctx, decodeRegistrationEntry(bytes("registration.wallet.entry")))).toBe(true)
    expect(verifyRegistration(ctx, decodeRegistrationEntry(bytes("refused.registration.operator")))).toBe(false)
    expect(verifyRegistration({ ...ctx, version: 4 }, r)).toBe(false)
  })

  test("Bond and Unbond as transaction actions, signed here byte for byte", () => {
    const bond: Action = { kind: "bond", validator, amount: 700n }
    const unbond: Action = { kind: "unbond", validator, amount: 200n }
    same("action.bond", encodeBody([bond]).subarray(4))
    same("action.unbond", encodeBody([unbond]).subarray(4))
    for (const [name, nonce, action] of [
      ["bond.tx_entry", 0n, bond],
      ["unbond.tx_entry", 1n, unbond],
    ] as const) {
      const tx = signTransaction(ctx, seed(15), nonce, encodeBody([action]))
      same(name, transactionEntry(tx))
      expect(decodeBody(tx.body)).toEqual([action])
    }
  })

  test("Bond and Unbond from wallets: EIP-712 types and digests, Solana texts, every signature", () => {
    same("eip712.bond_type", utf8.encode(eip712TypeString("BondStake")))
    same("eip712.unbond_type", utf8.encode(eip712TypeString("UnbondStake")))
    const bond: WalletOp = { kind: "bond", validator, amount: 700n }
    const unbond: WalletOp = { kind: "unbond", validator, amount: 200n }
    same("eth.bond.digest", eip712Digest(ctx, 2n, bond))
    same("eth.unbond.digest", eip712Digest(ctx, 3n, unbond))
    // The JSON a wallet is given carries the amount as a decimal string.
    expect(JSON.parse(eip712Json(ctx, 2n, bond)).message.amount).toBe("700")
    same("sol.bond.text", utf8.encode(solanaText(ctx, 0n, bond)))
    same("sol.unbond.text", utf8.encode(solanaText(ctx, 1n, unbond)))
    for (const [name, op] of [
      ["eth.bond.entry", bond],
      ["eth.unbond.entry", unbond],
      ["sol.bond.ocms.entry", bond],
      ["sol.bond.raw.entry", bond],
      ["sol.unbond.ocms.entry", unbond],
      ["sol.unbond.raw.entry", unbond],
    ] as const) {
      const entry = bytes(name)
      const action = decodeWalletActionEntry(entry)
      expect(action.op).toEqual(op)
      expect(toHex(walletActionEntry(action))).toBe(toHex(entry))
      expect({ name, verified: verifyWalletAction(ctx, action) }).toEqual({ name, verified: true })
    }
    for (const name of ["refused.wallet.bond_amount", "refused.wallet.eth_bond_amount"]) {
      const action = decodeWalletActionEntry(bytes(name))
      expect({ name, verified: verifyWalletAction(ctx, action) }).toEqual({ name, verified: false })
    }
  })

  test("the receipts: registered, slashed, a removed key, not the operator, bonded", () => {
    for (const [name, receipt] of [
      ["receipt.registered", { kind: "registration", outcome: "registered" }],
      ["receipt.evidence.slashed", { kind: "evidence", outcome: "slashed", slashed: 600n, ratePpb: 600_000_000 }],
      ["receipt.set_change.removed_key", { kind: "set-change", outcome: new Uint8Array([6]) }],
      ["wallet_outcome.bonded", { kind: "wallet", outcome: "bonded" }],
    ] as const) {
      same(name, encodeReceipt(receipt))
      expect(decodeReceipt(bytes(name))).toEqual(receipt)
    }
    expect(readActionResult(new Reader(bytes("result.not_operator")))).toEqual({
      kind: "rejected",
      reason: "not-operator",
    })
    expect(decodeReceipt(new Uint8Array([9, 2]))).toEqual({ kind: "evidence", outcome: "too-old" })
    expect(() => decodeReceipt(new Uint8Array([8, 3]))).toThrow()
    expect(() => decodeReceipt(new Uint8Array([7, 11]))).toThrow()
  })

  test("the stake elements: keys, values and leaves", () => {
    const registration = readStakeElement(bytes("element.registration"))
    expect(registration.kind).toBe("registration")
    same("element.registration.key_v2", validatorKey(0x06, registration.validator))
    const bond = readStakeElement(bytes("element.bond"))
    expect(bond).toMatchObject({ kind: "bond", bonded: 400n })
    same("element.bond.key_v2", validatorKey(0x07, bond.validator))
    const unbonding = readStakeElement(bytes("element.unbonding"))
    if (unbonding.kind !== "unbonding") throw new Error("unbonding")
    expect(unbonding.amount).toBe(200n)
    same("element.unbonding.key_v2", unbondingKey(unbonding.validator, unbonding.requestedAt))
    const caught = readStakeElement(bytes("element.caught"))
    expect(caught).toMatchObject({
      kind: "caught",
      record: { epoch: 3n, power: 2n, total: 10n, offenceTime: 0n, base: 1_000n, ratePpb: 600_000_000, slashed: 600n },
    })
    same("element.caught.key_v2", validatorKey(0x09, caught.validator))
    const served = readStakeElement(bytes("element.served"))
    expect(served.kind).toBe("served")
    same("element.served.key_v2", validatorKey(0x0a, served.validator))
    for (const name of ["burnt", "epoch"]) {
      // Not read by clients, but their keys are known to the tree.
      same(`element.${name}.key_v2`, elementKey(bytes(`element.${name}`)) as Uint8Array)
      expect(() => readStakeElement(bytes(`element.${name}`))).toThrow()
    }
    for (const name of ["bond", "caught"]) {
      const element = bytes(`element.${name}`)
      same(`element.${name}.leaf`, treeLeaf(treePath(elementKey(element) as Uint8Array), element))
    }
    // Every stake element's key is its tag and the fields before its value.
    for (const name of ["registration", "bond", "unbonding", "caught", "served"]) {
      expect(toHex(elementKey(bytes(`element.${name}`)) as Uint8Array)).toBe(vector(`element.${name}.key_v2`))
    }
  })
})

/** What the SDK does not need: evidence is built by nodes, and the rules run in execution. */
const NOT_FOR_CLIENTS: Record<string, string> = Object.fromEntries([
  ...[
    "evidence.proposals.entry",
    "evidence.votes.entry",
    "evidence.votes.id",
    "evidence.state.entry",
    "evidence.boundary.entry",
    "refused.identical",
    "refused.order",
    "refused.wrong_set",
    "refused.not_member",
    "refused.forged",
    "refused.other_chain",
    "refused.state_outside_epoch",
    "refused.too_old",
    "refused.unknown_epoch",
  ].map((n) => [n, "evidence: nodes build and check it (D-221)"]),
  ...[
    "rule.lone",
    "rule.correlated",
    "rule.never_lowered",
    "rule.cap",
    "rule.third",
    "rule.take",
    "rule.release",
    "rule.frozen_until",
    "rule.next_set",
    "rule.next_set_hash",
  ].map((n) => [n, "the rules run in execution; clients read their results"]),
])

test("every accountability vector is covered or listed with a reason", () => {
  const unaccounted = [...TABLE.keys()].filter((n) => !covered.has(n) && NOT_FOR_CLIENTS[n] === undefined)
  expect(unaccounted).toEqual([])
  expect(Object.keys(NOT_FOR_CLIENTS).filter((n) => !TABLE.has(n))).toEqual([])
  expect(publicKeyOf(seed(5)).length).toBe(32)
})
