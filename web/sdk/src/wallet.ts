/**
 * Wallet accounts and agent keys (W4, D-209, D-212), as the node encodes and
 * checks them (`crates/orderbook/src/wallet.rs`; the specification is
 * `docs/orderbook.md`, "Wallet accounts and agents"):
 *
 *     WalletAction     = scheme u8 ‖ address ‖ nonce u64 ‖ action ‖ proof
 *     action           = 0x00 Approve ‖ agent [32] ‖ name Bytes | 0x01 Revoke ‖ agent [32]
 *                      | 0x02 Bond ‖ validator [32] ‖ amount u64        (version 5, D-220)
 *                      | 0x03 Unbond ‖ validator [32] ‖ amount u64      (version 5)
 *     proof            = r [32] ‖ s [32] ‖ v u8                  (Ethereum)
 *                      | format u8 ‖ signature [64]              (Solana)
 *     AgentTransaction = account [32] ‖ agent [32] ‖ approval u64 ‖ nonce u64 ‖ body Bytes ‖ signature [64]
 *
 * The SDK builds what a wallet signs (EIP-712 typed data, the Solana text and
 * its off-chain envelope) and checks the signatures it gets back; it never
 * talks to a wallet (D-211). Every encoding is checked against
 * `crates/orderbook/tests/vectors/wallets.txt` (test/vectors.test.ts).
 */
import { ed25519 } from "@noble/curves/ed25519.js"
import { secp256k1 } from "@noble/curves/secp256k1.js"
import { keccak_256 } from "@noble/hashes/sha3.js"

import { DecodeError, Reader, Writer, decodeExact, encode } from "./codec.ts"
import { type ProtocolContext, writeContext } from "./context.ts"
import { digest } from "./domain.ts"
import { equalBytes, toHex } from "./hex.ts"
import { publicKeyOf } from "./keys.ts"
import { type Action, decodeBody } from "./orderbook.ts"
import { verdictOf } from "./signature.ts"
import { MAX_BODY_BYTES } from "./transaction.ts"

/** Payload entry kinds from protocol version 4 (D-212). */
export const ENTRY_WALLET_ACTION = 0x02
export const ENTRY_AGENT_TRANSACTION = 0x03
/** An approval lasts 30 days by block time (D-209). */
export const AGENT_LIFETIME_MS = 2_592_000_000n
/** Unexpired agents per account (D-212). */
export const MAX_AGENTS = 8
export const MAX_NAME = 32
/** What every approval states, in the typed data and the Solana text. */
export const NOTICE = "This key can place and cancel orders for 30 days. It cannot move funds."
/** What every bond states, in the typed data and the Solana text (D-220). */
export const BOND_NOTICE =
  "Bonded funds back this validator. Some or all are burnt if it signs conflicting statements."
/** Solana's off-chain message signing domain: `0xff ‖ "solana offchain"` (16 bytes). */
const OCMS_DOMAIN = new Uint8Array([0xff, ...new TextEncoder().encode("solana offchain")])

export type Wallet =
  | { readonly scheme: "ethereum"; readonly address: Uint8Array }
  | { readonly scheme: "solana"; readonly address: Uint8Array }

export type WalletOp =
  | { readonly kind: "approve"; readonly agent: Uint8Array; readonly name: string }
  | { readonly kind: "revoke"; readonly agent: Uint8Array }
  /** Version 5 (D-220): the wallet account's bond asset to the validator's bond. */
  | { readonly kind: "bond"; readonly validator: Uint8Array; readonly amount: bigint }
  /** Version 5: the validator's bond to its unbonding funds. */
  | { readonly kind: "unbond"; readonly validator: Uint8Array; readonly amount: bigint }

export type SolanaFormat = "offchain-v1" | "raw-text"

export type WalletProof =
  | { readonly scheme: "ethereum"; readonly signature: Uint8Array }
  | { readonly scheme: "solana"; readonly format: SolanaFormat; readonly signature: Uint8Array }

export interface WalletAction {
  readonly wallet: Wallet
  /** The wallet account's next nonce. */
  readonly nonce: bigint
  readonly op: WalletOp
  readonly proof: WalletProof
}

export interface AgentTransaction {
  /** The wallet account it acts for. */
  readonly account: Uint8Array
  readonly agent: Uint8Array
  /** The wallet nonce of the approval it acts under. */
  readonly approval: bigint
  /** The agent's own next nonce. */
  readonly nonce: bigint
  readonly body: Uint8Array
  readonly signature: Uint8Array
}

const utf8 = new TextEncoder()
const fromUtf8 = new TextDecoder("utf-8", { fatal: true })

/** 1 to 32 bytes of `A-Z a-z 0-9`, space, `.`, `_` and `-` (D-212). */
export function validAgentName(name: string): boolean {
  return /^[A-Za-z0-9 ._-]{1,32}$/.test(name)
}

/** Whether `key` may be an agent or a Solana wallet: canonical, not small-order (D-142). */
export function usableKey(key: Uint8Array): boolean {
  if (key.length !== 32) return false
  try {
    const point = ed25519.Point.fromBytes(key, true)
    return !point.isSmallOrder() && equalBytes(point.toBytes(), key)
  } catch {
    return false
  }
}

function schemeTag(wallet: Wallet): number {
  return wallet.scheme === "ethereum" ? 0x01 : 0x02
}

/** `H_wallet-account-id(scheme ‖ address)`: never a key account's ID. */
export function walletAccountId(wallet: Wallet): Uint8Array {
  return digest("wallet-account-id", new Writer().u8(schemeTag(wallet)).raw(wallet.address).finish())
}

function writeWallet(w: Writer, wallet: Wallet): Writer {
  return w.u8(schemeTag(wallet)).raw(wallet.address, wallet.scheme === "ethereum" ? 20 : 32)
}

function writeOp(w: Writer, op: WalletOp): Writer {
  switch (op.kind) {
    case "approve":
      return w.u8(0).raw(op.agent, 32).bytes(utf8.encode(op.name))
    case "revoke":
      return w.u8(1).raw(op.agent, 32)
    case "bond":
      return w.u8(2).raw(op.validator, 32).u64(op.amount)
    case "unbond":
      return w.u8(3).raw(op.validator, 32).u64(op.amount)
  }
}

export function writeWalletAction(w: Writer, a: WalletAction): Writer {
  writeOp(writeWallet(w, a.wallet).u64(a.nonce), a.op)
  if (a.proof.scheme === "ethereum") return w.raw(a.proof.signature, 65)
  return w.u8(a.proof.format === "offchain-v1" ? 0 : 1).raw(a.proof.signature, 64)
}

/** The payload entry `0x02 ‖ WalletAction`, as `POST /entry` takes it. */
export function walletActionEntry(a: WalletAction): Uint8Array {
  return encode((w) => writeWalletAction(w.u8(ENTRY_WALLET_ACTION), a))
}

export function readWalletAction(r: Reader): WalletAction {
  const tag = r.u8()
  if (tag !== 1 && tag !== 2) throw new DecodeError(`wallet scheme ${tag}`)
  const wallet: Wallet =
    tag === 1 ? { scheme: "ethereum", address: r.raw(20) } : { scheme: "solana", address: r.raw(32) }
  const nonce = r.u64()
  const kind = r.u8()
  let op: WalletOp
  if (kind === 0) {
    const agent = r.raw(32)
    const name = fromUtf8.decode(r.bytesField(MAX_NAME))
    if (!validAgentName(name)) throw new DecodeError("agent name")
    op = { kind: "approve", agent, name }
  } else if (kind === 1) {
    op = { kind: "revoke", agent: r.raw(32) }
  } else if (kind === 2) {
    op = { kind: "bond", validator: r.raw(32), amount: r.u64() }
  } else if (kind === 3) {
    op = { kind: "unbond", validator: r.raw(32), amount: r.u64() }
  } else {
    throw new DecodeError(`wallet action ${kind}`)
  }
  let proof: WalletProof
  if (wallet.scheme === "ethereum") {
    const signature = r.raw(65)
    if (signature[64] !== 27 && signature[64] !== 28) throw new DecodeError("v is 27 or 28")
    proof = { scheme: "ethereum", signature }
  } else {
    const format = r.u8()
    if (format !== 0 && format !== 1) throw new DecodeError(`solana format ${format}`)
    proof = { scheme: "solana", format: format === 0 ? "offchain-v1" : "raw-text", signature: r.raw(64) }
  }
  return { wallet, nonce, op, proof }
}

/** A `0x02` payload entry's wallet action. */
export function decodeWalletActionEntry(entry: Uint8Array): WalletAction {
  if (entry[0] !== ENTRY_WALLET_ACTION) throw new DecodeError("not a wallet action entry")
  return decodeExact(entry.subarray(1), readWalletAction)
}

/** `H_wallet-action(context ‖ scheme ‖ address ‖ nonce ‖ action)`: its ID in `/tx/{id}`. */
export function walletActionId(context: ProtocolContext, a: WalletAction): Uint8Array {
  return digest(
    "wallet-action",
    encode((w) => writeOp(writeWallet(writeContext(w, context), a.wallet).u64(a.nonce), a.op))
  )
}

// ---- What an Ethereum wallet signs: EIP-712 typed data (D-212) ----

const EIP712_TYPES = {
  EIP712Domain: [
    { name: "name", type: "string" },
    { name: "version", type: "string" },
  ],
  ApproveAgent: [
    { name: "chain", type: "bytes32" },
    { name: "accountNonce", type: "uint64" },
    { name: "agent", type: "bytes32" },
    { name: "agentName", type: "string" },
    { name: "notice", type: "string" },
  ],
  RevokeAgent: [
    { name: "chain", type: "bytes32" },
    { name: "accountNonce", type: "uint64" },
    { name: "agent", type: "bytes32" },
  ],
  BondStake: [
    { name: "chain", type: "bytes32" },
    { name: "accountNonce", type: "uint64" },
    { name: "validator", type: "bytes32" },
    { name: "amount", type: "uint64" },
    { name: "notice", type: "string" },
  ],
  UnbondStake: [
    { name: "chain", type: "bytes32" },
    { name: "accountNonce", type: "uint64" },
    { name: "validator", type: "bytes32" },
    { name: "amount", type: "uint64" },
  ],
} as const

/** An EIP-712 type's encoding, e.g. `RevokeAgent(bytes32 chain,uint64 accountNonce,bytes32 agent)`. */
export function eip712TypeString(name: keyof typeof EIP712_TYPES): string {
  return typeString(name)
}

/** The domain separator of `{name: "Sagittarius", version: "1"}`. */
export function eip712DomainSeparator(): Uint8Array {
  return k(concat(k(utf8.encode(typeString("EIP712Domain"))), k(utf8.encode("Sagittarius")), k(utf8.encode("1"))))
}

function typeString(name: keyof typeof EIP712_TYPES): string {
  return `${name}(${EIP712_TYPES[name].map((f) => `${f.type} ${f.name}`).join(",")})`
}

const k = (bytes: Uint8Array) => keccak_256(bytes)
const word = (n: bigint) => new Writer().raw(new Uint8Array(24)).u64(n).finish()
const concat = (...parts: Uint8Array[]) => {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0))
  let at = 0
  for (const p of parts) {
    out.set(p, at)
    at += p.length
  }
  return out
}

/**
 * The typed data an Ethereum wallet signs (`eth_signTypedData_v4`): no
 * `chainId` in the domain; the Sagittarius chain and the account's next
 * nonce in the message. Shaped as viem's `signTypedData` takes it.
 */
export function walletTypedData(context: ProtocolContext, nonce: bigint, op: WalletOp) {
  const domain = { name: "Sagittarius", version: "1" } as const
  const chain = `0x${toHex(context.chainId)}`
  switch (op.kind) {
    case "approve":
      return {
        domain,
        types: { ApproveAgent: EIP712_TYPES.ApproveAgent },
        primaryType: "ApproveAgent",
        message: { chain, accountNonce: nonce, agent: `0x${toHex(op.agent)}`, agentName: op.name, notice: NOTICE },
      } as const
    case "revoke":
      return {
        domain,
        types: { RevokeAgent: EIP712_TYPES.RevokeAgent },
        primaryType: "RevokeAgent",
        message: { chain, accountNonce: nonce, agent: `0x${toHex(op.agent)}` },
      } as const
    case "bond":
      return {
        domain,
        types: { BondStake: EIP712_TYPES.BondStake },
        primaryType: "BondStake",
        message: { chain, accountNonce: nonce, validator: `0x${toHex(op.validator)}`, amount: op.amount, notice: BOND_NOTICE },
      } as const
    case "unbond":
      return {
        domain,
        types: { UnbondStake: EIP712_TYPES.UnbondStake },
        primaryType: "UnbondStake",
        message: { chain, accountNonce: nonce, validator: `0x${toHex(op.validator)}`, amount: op.amount },
      } as const
  }
}

/**
 * [`walletTypedData`] as the JSON `eth_signTypedData_v4` takes (D-215):
 * `EIP712Domain` among the types, integers as decimal strings.
 */
export function eip712Json(context: ProtocolContext, nonce: bigint, op: WalletOp): string {
  const data = walletTypedData(context, nonce, op)
  const message: Record<string, unknown> = { ...data.message, accountNonce: nonce.toString() }
  if (op.kind === "bond" || op.kind === "unbond") message.amount = op.amount.toString()
  return JSON.stringify({
    ...data,
    types: { EIP712Domain: EIP712_TYPES.EIP712Domain, ...data.types },
    message,
  })
}

/** The EIP-712 digest of [`walletTypedData`], as the node computes it. */
export function eip712Digest(context: ProtocolContext, nonce: bigint, op: WalletOp): Uint8Array {
  const separator = eip712DomainSeparator()
  let message: Uint8Array
  switch (op.kind) {
    case "approve":
      message = concat(
        k(utf8.encode(typeString("ApproveAgent"))),
        context.chainId,
        word(nonce),
        op.agent,
        k(utf8.encode(op.name)),
        k(utf8.encode(NOTICE))
      )
      break
    case "revoke":
      message = concat(k(utf8.encode(typeString("RevokeAgent"))), context.chainId, word(nonce), op.agent)
      break
    case "bond":
      message = concat(
        k(utf8.encode(typeString("BondStake"))),
        context.chainId,
        word(nonce),
        op.validator,
        word(op.amount),
        k(utf8.encode(BOND_NOTICE))
      )
      break
    case "unbond":
      message = concat(
        k(utf8.encode(typeString("UnbondStake"))),
        context.chainId,
        word(nonce),
        op.validator,
        word(op.amount)
      )
      break
  }
  return k(concat(new Uint8Array([0x19, 0x01]), separator, k(message)))
}

/**
 * The Ethereum address that signed `digest` with `r ‖ s ‖ v`, or
 * `undefined`: `v` 27 or 28, `r` and `s` in range, low `s` only (D-212).
 */
export function recoverEthereumAddress(digest: Uint8Array, signature: Uint8Array): Uint8Array | undefined {
  if (signature.length !== 65) return undefined
  const v = signature[64]
  if (v !== 27 && v !== 28) return undefined
  try {
    const sig = secp256k1.Signature.fromBytes(signature.subarray(0, 64), "compact")
    if (sig.hasHighS()) return undefined
    const key = sig.addRecoveryBit(v - 27).recoverPublicKey(digest).toBytes(false)
    return k(key.subarray(1)).slice(12)
  } catch {
    return undefined
  }
}

/** `r ‖ s ‖ v` from the 65-byte `0x…` hex a wallet returns (`v` 27/28, or 0/1 normalized). */
export function ethereumSignature(hex: string): Uint8Array {
  const text = hex.startsWith("0x") ? hex.slice(2) : hex
  if (!/^[0-9a-fA-F]{130}$/.test(text)) throw new RangeError("expected a 65-byte signature")
  const out = Uint8Array.from(text.match(/../g) as string[], (b) => parseInt(b, 16))
  if (out[64] === 0 || out[64] === 1) out[64] = (out[64] as number) + 27
  return out
}

// ---- What a Solana wallet signs: one canonical text (D-212) ----

/** The canonical text a Solana wallet shows and signs. */
export function solanaText(context: ProtocolContext, nonce: bigint, op: WalletOp): string {
  const head = [`Chain: ${toHex(context.chainId)}`, `Account nonce: ${nonce}`]
  switch (op.kind) {
    case "approve":
      return [
        "Sagittarius: approve an agent key for this account",
        ...head,
        `Agent: ${toHex(op.agent)}`,
        `Agent name: ${op.name}`,
        NOTICE,
      ].join("\n")
    case "revoke":
      return ["Sagittarius: revoke an agent key of this account", ...head, `Agent: ${toHex(op.agent)}`].join("\n")
    case "bond":
      return [
        "Sagittarius: bond stake to a validator",
        ...head,
        `Validator: ${toHex(op.validator)}`,
        `Amount: ${op.amount}`,
        BOND_NOTICE,
      ].join("\n")
    case "unbond":
      return [
        "Sagittarius: unbond stake from a validator",
        ...head,
        `Validator: ${toHex(op.validator)}`,
        `Amount: ${op.amount}`,
      ].join("\n")
  }
}

/** The bytes a Solana wallet signs in `format`: the off-chain message v1 envelope, or the text. */
export function solanaMessage(
  context: ProtocolContext,
  address: Uint8Array,
  nonce: bigint,
  op: WalletOp,
  format: SolanaFormat
): Uint8Array {
  const text = utf8.encode(solanaText(context, nonce, op))
  if (format === "raw-text") return text
  return concat(OCMS_DOMAIN, new Uint8Array([0x01, 0x01]), address, text)
}

/** Whether the wallet signed `a` for `context`, as the node checks it. */
export function verifyWalletAction(context: ProtocolContext, a: WalletAction): boolean {
  if ((a.op.kind === "approve" || a.op.kind === "revoke") && !usableKey(a.op.agent)) return false
  if (a.op.kind === "approve" && !validAgentName(a.op.name)) return false
  if (a.wallet.scheme === "ethereum" && a.proof.scheme === "ethereum") {
    const signer = recoverEthereumAddress(eip712Digest(context, a.nonce, a.op), a.proof.signature)
    return signer !== undefined && equalBytes(signer, a.wallet.address)
  }
  if (a.wallet.scheme === "solana" && a.proof.scheme === "solana") {
    if (!usableKey(a.wallet.address)) return false
    const message = solanaMessage(context, a.wallet.address, a.nonce, a.op, a.proof.format)
    return verdictOf(a.wallet.address, message, a.proof.signature) === 0
  }
  return false
}

// ---- Agent transactions ----

/** `context ‖ account ‖ agent ‖ approval ‖ nonce ‖ body Bytes`: what an agent signs, as a digest. */
export function agentPreimage(
  context: ProtocolContext,
  account: Uint8Array,
  agent: Uint8Array,
  approval: bigint,
  nonce: bigint,
  body: Uint8Array
): Uint8Array {
  return encode((w) =>
    writeContext(w, context).raw(account, 32).raw(agent, 32).u64(approval).u64(nonce).bytes(body)
  )
}

/** An agent's transaction for a wallet account, signed with the agent's secret key. */
export function signAgentTransaction(
  context: ProtocolContext,
  secretKey: Uint8Array,
  account: Uint8Array,
  approval: bigint,
  nonce: bigint,
  body: Uint8Array
): AgentTransaction {
  const agent = publicKeyOf(secretKey)
  const signed = digest("agent-signature", agentPreimage(context, account, agent, approval, nonce, body))
  return { account, agent, approval, nonce, body, signature: ed25519.sign(signed, secretKey) }
}

/**
 * An agent key the SDK never sees as bytes (D-215): its public key, and a
 * function signing a 32-byte message with Ed25519 (RFC 8032), such as a
 * non-extractable WebCrypto key's.
 */
export interface AgentSigner {
  readonly publicKey: Uint8Array
  sign(message: Uint8Array): Promise<Uint8Array>
}

/** `signAgentTransaction` through an `AgentSigner`; the signature is checked before it is returned. */
export async function signAgentTransactionWith(
  context: ProtocolContext,
  signer: AgentSigner,
  account: Uint8Array,
  approval: bigint,
  nonce: bigint,
  body: Uint8Array
): Promise<AgentTransaction> {
  const agent = signer.publicKey
  const signed = digest("agent-signature", agentPreimage(context, account, agent, approval, nonce, body))
  const signature = await signer.sign(signed)
  const tx = { account, agent, approval, nonce, body, signature }
  if (signature.length !== 64 || !verifyAgentTransaction(context, tx)) {
    throw new Error("the agent key signed something else")
  }
  return tx
}

export function verifyAgentTransaction(context: ProtocolContext, tx: AgentTransaction): boolean {
  const statement = agentPreimage(context, tx.account, tx.agent, tx.approval, tx.nonce, tx.body)
  return verdictOf(tx.agent, digest("agent-signature", statement), tx.signature) === 0
}

/** `H_agent-transaction(preimage)`: its ID in `/tx/{id}`. */
export function agentTransactionId(context: ProtocolContext, tx: AgentTransaction): Uint8Array {
  return digest("agent-transaction", agentPreimage(context, tx.account, tx.agent, tx.approval, tx.nonce, tx.body))
}

/** Whether an agent may send these actions: places and cancels only (D-209). */
export function agentMaySend(actions: readonly Action[]): boolean {
  return actions.every((a) => a.kind === "place" || a.kind === "cancel")
}

export function writeAgentTransaction(w: Writer, tx: AgentTransaction): Writer {
  return w
    .raw(tx.account, 32)
    .raw(tx.agent, 32)
    .u64(tx.approval)
    .u64(tx.nonce)
    .bytes(tx.body)
    .raw(tx.signature, 64)
}

/** The payload entry `0x03 ‖ AgentTransaction`, as `POST /entry` takes it. */
export function agentTransactionEntry(tx: AgentTransaction): Uint8Array {
  return encode((w) => writeAgentTransaction(w.u8(ENTRY_AGENT_TRANSACTION), tx))
}

export function readAgentTransaction(r: Reader): AgentTransaction {
  return {
    account: r.raw(32),
    agent: r.raw(32),
    approval: r.u64(),
    nonce: r.u64(),
    body: r.bytesField(MAX_BODY_BYTES),
    signature: r.raw(64),
  }
}

export function decodeAgentTransactionEntry(entry: Uint8Array): AgentTransaction {
  if (entry[0] !== ENTRY_AGENT_TRANSACTION) throw new DecodeError("not an agent transaction entry")
  const tx = decodeExact(entry.subarray(1), readAgentTransaction)
  decodeBody(tx.body)
  return tx
}

// ---- Agent records (state element 0x05) ----

export interface AgentRecord {
  readonly approval: bigint
  /** Block time (ms) from which it no longer acts. */
  readonly expiresAt: bigint
  readonly nonce: bigint
  readonly name: string
}

/** `0x05 ‖ account ‖ agent ‖ approval ‖ expires_at ‖ nonce ‖ name Bytes`. */
export function agentElement(account: Uint8Array, agent: Uint8Array, record: AgentRecord): Uint8Array {
  return new Writer()
    .u8(5)
    .raw(account, 32)
    .raw(agent, 32)
    .u64(record.approval)
    .u64(record.expiresAt)
    .u64(record.nonce)
    .bytes(utf8.encode(record.name))
    .finish()
}

/** The record an agent element holds; throws [`DecodeError`] if it is not one. */
export function readAgentElement(element: Uint8Array): {
  readonly account: Uint8Array
  readonly agent: Uint8Array
  readonly record: AgentRecord
} {
  return decodeExact(element, (r) => {
    if (r.u8() !== 5) throw new DecodeError("not an agent element")
    const account = r.raw(32)
    const agent = r.raw(32)
    const approval = r.u64()
    const expiresAt = r.u64()
    const nonce = r.u64()
    const name = fromUtf8.decode(r.bytesField(MAX_NAME))
    return { account, agent, record: { approval, expiresAt, nonce, name } }
  })
}
