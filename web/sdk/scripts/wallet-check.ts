/**
 * W4.6 (D-209 to D-214): the SDK against running version 4 nodes, as the
 * app will use it. Two stand-in wallets (an Ethereum key signing EIP-712
 * typed data, a Solana key signing the off-chain envelope and raw text) are
 * funded by the devnet faucet, each approves an agent through `POST /entry`,
 * the agents trade, and every node's answers are checked by the light
 * client from the genesis file: the agents' records, the accounts' nonces,
 * the agents' orders as the wallet accounts'. Then one wallet revokes its
 * agent: proven absent everywhere, its next transaction refused.
 * scripts/devnet.py runs this on version 4 with `--light-client`.
 *
 *   bun scripts/wallet-check.ts --genesis FILE --faucet-key FILE http://host:port [...]
 *
 * Each agent transaction, sent again, is refused by every node (W4.7).
 *
 * Prints one JSON line per step; exits 1 on any failure.
 */
import { readFileSync } from "node:fs"

import { ed25519 } from "@noble/curves/ed25519.js"
import { secp256k1 } from "@noble/curves/secp256k1.js"
import { keccak_256 } from "@noble/hashes/sha3.js"

import {
  type Action,
  LightClient,
  NodeApiError,
  NodeClient,
  type ProtocolContext,
  type Wallet,
  type WalletAction,
  type WalletOp,
  accountId,
  agentTransactionEntry,
  contextOfGenesis,
  eip712Digest,
  encodeBody,
  fromHex,
  publicKeyOf,
  signAgentTransaction,
  signTransaction,
  solanaMessage,
  toHex,
  verifyWalletAction,
  walletAccountId,
  walletActionEntry,
} from "../src/index.ts"

function argument(name: string): string {
  const at = process.argv.indexOf(`--${name}`)
  const value = at < 0 ? undefined : process.argv[at + 1]
  if (value === undefined) throw new Error(`--${name} is required`)
  return value
}

const genesis = fromHex(readFileSync(argument("genesis"), "utf8").trim())
const faucetKey = fromHex(readFileSync(argument("faucet-key"), "utf8").trim())
const apis = process.argv.slice(2).filter((a) => a.startsWith("http"))
if (apis.length === 0) throw new Error("no node APIs given")
const nodes = apis.map((api) => new NodeClient({ baseUrl: api }))
const ctx: ProtocolContext = contextOfGenesis(genesis)
if (ctx.version < 4) throw new Error(`protocol version ${ctx.version}: wallets need 4`)

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms))
const json = (v: unknown) => JSON.stringify(v, (_, x) => (typeof x === "bigint" ? `${x}` : x))
const step = (name: string, detail: Record<string, unknown> = {}) => console.log(json({ step: name, ...detail }))
const node = (i: number) => nodes[i % nodes.length] as NodeClient

/** Waits until every node shows `id` committed, and returns its receipt. */
async function committed(id: string) {
  const deadline = Date.now() + 60_000
  for (const n of nodes) {
    for (;;) {
      const s = await n.transaction(id)
      if (s.status === "committed") break
      if (Date.now() > deadline) throw new Error(`${id} did not commit everywhere`)
      await sleep(200)
    }
  }
  const s = await node(0).transaction(id)
  if (s.status !== "committed") throw new Error("not committed")
  return s.receipt
}

// The stand-in wallets.
const ethSecret = new Uint8Array(32).fill(0x46)
const ethPublic = secp256k1.getPublicKey(ethSecret, false)
const eth: Wallet = { scheme: "ethereum", address: keccak_256(ethPublic.subarray(1)).slice(12) }
const solSecret = new Uint8Array(32).fill(0x21)
const sol: Wallet = { scheme: "solana", address: publicKeyOf(solSecret) }

/** What an Ethereum wallet returns for the typed data: `r ‖ s ‖ v`. */
function ethSign(nonce: bigint, op: WalletOp): Uint8Array {
  const rec = secp256k1.sign(eip712Digest(ctx, nonce, op), ethSecret, { prehash: false, format: "recovered" })
  const out = new Uint8Array(65)
  out.set(rec.subarray(1), 0)
  out[64] = 27 + (rec[0] as number)
  return out
}

function walletAction(wallet: Wallet, nonce: bigint, op: WalletOp, format: "offchain-v1" | "raw-text"): WalletAction {
  const action: WalletAction =
    wallet.scheme === "ethereum"
      ? { wallet, nonce, op, proof: { scheme: "ethereum", signature: ethSign(nonce, op) } }
      : {
          wallet,
          nonce,
          op,
          proof: {
            scheme: "solana",
            format,
            signature: ed25519.sign(solanaMessage(ctx, wallet.address, nonce, op, format), solSecret),
          },
        }
  if (!verifyWalletAction(ctx, action)) throw new Error("the SDK refuses its own wallet action")
  return action
}

async function main() {
  // The faucet funds both wallet accounts (D-210).
  const faucet = accountId(publicKeyOf(faucetKey))
  const mints: Action[] = [eth, sol].flatMap((w) =>
    [0, 1].map((asset): Action => ({ kind: "mint", asset, to: walletAccountId(w), amount: 10n ** 12n }))
  )
  const nonce = (await node(0).account(faucet)).nonce
  const funded = await node(0).submit(signTransaction(ctx, faucetKey, nonce, encodeBody(mints)))
  const fundedReceipt = await committed(funded.id)
  if (fundedReceipt.kind !== "applied") throw new Error(`mint: ${fundedReceipt.kind}`)
  step("funded", { accounts: [eth, sol].map((w) => toHex(walletAccountId(w))) })

  // Each wallet approves an agent, through a different node each.
  const agents = [new Uint8Array(32).fill(0x61), new Uint8Array(32).fill(0x62)]
  const wallets: [Wallet, Uint8Array, "offchain-v1" | "raw-text"][] = [
    [eth, agents[0] as Uint8Array, "raw-text"],
    [sol, agents[1] as Uint8Array, "offchain-v1"],
  ]
  for (const [i, [wallet, secret, format]] of wallets.entries()) {
    const op: WalletOp = { kind: "approve", agent: publicKeyOf(secret), name: `Device ${i + 1}` }
    const sent = await node(i + 1).submitEntry(walletActionEntry(walletAction(wallet, 0n, op, format)))
    const receipt = await committed(sent.id)
    if (receipt.kind !== "wallet" || receipt.outcome !== "approved") throw new Error(`approve: ${json(receipt)}`)
    step("approved", { wallet: wallet.scheme, id: sent.id })
  }

  // Each agent rests a bid for its wallet account.
  const orders: string[] = []
  const signed: Uint8Array[] = []
  for (const [i, [wallet, secret]] of wallets.entries()) {
    const body = encodeBody([{ kind: "place", market: 0, side: "bid", price: 1_000_000n + BigInt(i), size: 1n, tif: "gtc" }])
    const tx = signAgentTransaction(ctx, secret, walletAccountId(wallet), 0n, 0n, body)
    signed.push(agentTransactionEntry(tx))
    const sent = await node(i + 2).submitEntry(agentTransactionEntry(tx))
    const receipt = await committed(sent.id)
    if (receipt.kind !== "applied" || receipt.results[0]?.kind !== "placed") throw new Error(`agent bid: ${json(receipt)}`)
    orders.push(sent.id)
  }
  step("agents traded", { ids: orders })

  // W4.7's exit gate: a replayed agent transaction is refused on every node.
  for (const [n, client] of nodes.entries()) {
    for (const entry of signed) {
      try {
        const answer = await client.submitEntry(entry)
        throw new Error(`node ${n} took a replayed agent transaction (${answer.status})`)
      } catch (e) {
        if (!(e instanceof NodeApiError) || !/stale/.test(e.message)) throw e
      }
    }
  }
  step("replays refused", { nodes: nodes.length })

  // Every node, checked by the light client from genesis.
  const verifyEverywhere = async (expectAgents: boolean[]) => {
    for (const [n, client] of nodes.entries()) {
      const light = await LightClient.open(genesis)
      await light.sync((from) => client.epochs(from))
      const deadline = Date.now() + 60_000
      for (const [i, [wallet, secret]] of wallets.entries()) {
        const account = walletAccountId(wallet)
        const agent = publicKeyOf(secret)
        for (;;) {
          try {
            const proven = light.verifyAgent(await client.agentProof(account, agent), account, agent)
            const account_ = light.verifyAccount(await client.accountProof(account), account)
            const wanted = expectAgents[i] ? 1n : 2n
            if ((proven.record !== null) === expectAgents[i] && account_.nonce === wanted) {
              if (proven.record !== null && proven.record.name !== `Device ${i + 1}`) {
                throw new Error("the agent's name")
              }
              if (expectAgents[i]) {
                for (const o of (await client.accountOrders(account)).orders) {
                  if (o.order.height > proven.height) continue
                  const v = light.verifyOrder(await client.orderProof(o.market, o.order), o.market, o.order)
                  if (v.resting === null || toHex(v.resting.owner) !== toHex(account)) {
                    throw new Error("the agent's order is not the wallet account's")
                  }
                }
              }
              break
            }
          } catch (e) {
            if (!(e instanceof NodeApiError) || e.status !== 503) throw e
          }
          if (Date.now() > deadline) throw new Error(`node ${n}: not certified as expected`)
          await sleep(500)
          await light.sync((from) => client.epochs(from))
        }
      }
      step("verified", { node: n, agents: expectAgents })
    }
  }
  await verifyEverywhere([true, true])

  // The Solana wallet revokes its agent (raw text this time).
  const revoke: WalletOp = { kind: "revoke", agent: publicKeyOf(agents[1] as Uint8Array) }
  const sent = await node(3).submitEntry(walletActionEntry(walletAction(sol, 1n, revoke, "raw-text")))
  const receipt = await committed(sent.id)
  if (receipt.kind !== "wallet" || receipt.outcome !== "revoked") throw new Error(`revoke: ${json(receipt)}`)
  step("revoked")
  await verifyEverywhere([true, false])
  const body = encodeBody([{ kind: "place", market: 0, side: "bid", price: 1_000_000n, size: 1n, tif: "gtc" }])
  const late = signAgentTransaction(ctx, agents[1] as Uint8Array, walletAccountId(sol), 0n, 1n, body)
  for (const [n, client] of nodes.entries()) {
    try {
      await client.submitEntry(agentTransactionEntry(late))
      throw new Error(`node ${n} admitted a revoked agent's transaction`)
    } catch (e) {
      if (!(e instanceof NodeApiError) || !/unknown agent/.test(e.message)) throw e
    }
  }
  step("refused after revocation", { nodes: nodes.length })
}

main().then(
  () => process.exit(0),
  (e) => {
    console.log(json({ error: e instanceof Error ? e.message : String(e) }))
    process.exit(1)
  }
)
