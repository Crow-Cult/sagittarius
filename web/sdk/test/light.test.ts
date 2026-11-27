/**
 * M8, E8.5 (D-198): the light client on a chain made here, with its own
 * validator keys: links followed across set changes, forged links and a
 * superseded set's certificate refused, the cache resumed and reset, and
 * account and order proofs verified or refused.
 */
import { describe, expect, test } from "bun:test"
import { ed25519 } from "@noble/curves/ed25519.js"

import {
  type AccountProof,
  type AgentProof,
  type ValidatorProof,
  agentElement,
  unbondingKey,
  validatorKey,
  agentKey,
  COMMITMENT_LTHASH,
  COMMITMENT_TREE,
  type EpochsPage,
  LightClient,
  MemorySetCache,
  type OrderId,
  type OrderProof,
  Refused,
  type StateClaim,
  type StateProof,
  type ValidatorEntry,
  Writer,
  balanceKey,
  decodeExact,
  readStateCertificate,
  digest,
  elementKey,
  encode,
  nonceKey,
  orderKey,
  publicKeyOf,
  setHash,
  stateStatement,
  toHex,
  treeLeaf,
  treeNode,
  treePath,
  treeRoot,
  writeStateCertificate,
  writeValidatorEntry,
} from "../src/index.ts"

const L = 1000n
const seed = (byte: number) => new Uint8Array(32).fill(byte)

function entries(seeds: number[], power = 1n): { entries: ValidatorEntry[]; keys: Map<string, number> } {
  const keys = new Map<string, number>()
  const list = seeds.map((s) => {
    const publicKey = publicKeyOf(seed(s))
    const id = digest("validator-id", publicKey)
    keys.set(toHex(id), s)
    return { id, publicKey, power }
  })
  list.sort((a, b) => (toHex(a.id) < toHex(b.id) ? -1 : 1))
  return { entries: list, keys }
}

const SETS = [entries([1, 2, 3, 4]), entries([1, 2, 3, 4]), entries([5, 6, 7, 8]), entries([5, 6, 7, 9])]

const config = encode((w) => {
  w.u16(3).seq(SETS[0]!.entries, writeValidatorEntry)
  w.u64(250n).u64(1000n).u64(30_000n)
  w.u32(65_536).u32(10_000).u32(4_194_304).u32(64)
  w.u8(1)
  w.seq(
    [
      { id: 0, symbol: "BTC", decimals: 8 },
      { id: 1, symbol: "USDC", decimals: 6 },
    ],
    (x, a) => x.u32(a.id).bytes(new TextEncoder().encode(a.symbol)).u8(a.decimals)
  )
  w.seq([0], (x) => x.u32(0).u32(0).u32(1).u64(10_000n).u64(1n).u64(1n).u16(10).u16(20))
  w.u32(0).raw(new Uint8Array(32)).u8(0)
  w.u64(L)
})
const chainId = digest("protocol-config", config)
const context = { chainId, version: 3 }

/** A certificate over `claim` by the seeds of `set` at `signers` (indices). */
function certify(epoch: bigint, set: (typeof SETS)[number], claim: StateClaim, signers = [0, 1, 2, 3]): Uint8Array {
  const statement = stateStatement(context, epoch, claim)
  const message = digest("state-signature", statement)
  let bits = 0n
  const signatures: Uint8Array[] = []
  for (const i of [...signers].sort()) {
    bits |= 1n << BigInt(i)
    const s = set.keys.get(toHex(set.entries[i]!.id))!
    signatures.push(ed25519.sign(message, seed(s)))
  }
  return encode((w) => writeStateCertificate(w, { epoch, claim, signers: bits, signatures }))
}

/** Epoch `e`'s link: its boundary certificate naming epoch `e + 1`'s set. */
interface LinkOptions {
  signedBy?: number
  next?: number
  carry?: number
  /** The set named and carried, in place of `next`'s. */
  entries?: ValidatorEntry[]
  height?: bigint
  signers?: number[]
  commitment?: number
  /** The epoch the certificate names, in place of `e`. */
  certEpoch?: bigint
}

function link(e: number, options: LinkOptions = {}): Uint8Array {
  const next = options.entries ?? SETS[options.next ?? e + 1]!.entries
  const signer = SETS[options.signedBy ?? e]!
  const height = options.height ?? BigInt(e + 1) * L
  const claim: StateClaim = {
    height,
    blockId: new Uint8Array(32).fill(e + 1),
    commitment: options.commitment ?? COMMITMENT_LTHASH,
    stateRoot: new Uint8Array(32).fill(0x33),
    nextSetHash: setHash(BigInt(e + 1), next),
  }
  const cert = certify(options.certEpoch ?? BigInt(e), signer, claim, options.signers)
  const carried = options.entries ?? SETS[options.carry ?? options.next ?? e + 1]!.entries
  return new Writer().raw(cert).seq(carried, writeValidatorEntry).finish()
}

/** A node answering `/epochs` with `links`, `perPage` at a time. */
function pages(links: Uint8Array[], perPage = 2, calls: bigint[] = []): (from: bigint) => Promise<EpochsPage> {
  return async (from) => {
    calls.push(from)
    const end = Math.min(links.length, Number(from) + perPage)
    const out = []
    for (let e = Number(from); e < end; e++) out.push({ epoch: BigInt(e), link: toHex(links[e]!) })
    return { from, epoch: BigInt(links.length), links: out, next: end < links.length ? BigInt(end) : null }
  }
}

const LINKS = [link(0), link(1), link(2)]

describe("epoch links (D-171, D-198)", () => {
  test("followed across set changes, a page at a time", async () => {
    const client = await LightClient.open(config, { chainId: toHex(chainId) })
    expect(client.epoch).toBe(0n)
    const calls: bigint[] = []
    expect(await client.sync(pages(LINKS, 2, calls))).toBe(3n)
    expect(calls).toEqual([0n, 2n])
    for (let e = 0; e < 4; e++) {
      expect(client.setOf(BigInt(e))?.entries.map((v) => toHex(v.id))).toEqual(SETS[e]!.entries.map((v) => toHex(v.id)))
    }
  })

  test("syncs asked for at once follow the links one at a time (W4.7)", async () => {
    // The app proves an account, its orders and its agents at once, and each
    // syncs when its answer names a newer epoch. Two pages fetched for the
    // same epoch must not be taken one after the other.
    const client = await LightClient.open(config, { chainId: toHex(chainId) })
    const calls: bigint[] = []
    const slow = pages(LINKS, 1, calls)
    const fetchPage = async (from: bigint) => {
      await new Promise((r) => setTimeout(r, 5))
      return slow(from)
    }
    expect(await Promise.all([client.sync(fetchPage), client.sync(fetchPage), client.sync(fetchPage)])).toEqual([
      3n,
      3n,
      3n,
    ])
    expect(calls).toEqual([0n, 1n, 2n, 3n, 3n])
  })

  test("the wrong genesis, or a forged link, is refused", async () => {
    await expect(LightClient.open(config, { chainId: "00".repeat(32) })).rejects.toThrow(Refused)
    const forged = [
      ["below quorum", link(0, { signers: [0, 1] }), /needed/],
      ["signed by the next set", link(1, { signedBy: 2 }), /signature|outside/],
      ["carrying a set it does not name", link(0, { carry: 2 }), /does not prove the next set/],
      ["at another boundary", link(0, { height: 2000n }), /does not prove the next set/],
      ["at a height that is not a boundary", link(0, { height: 990n }), /does not decode/],
      ["certified under commitment 2", link(0, { commitment: COMMITMENT_TREE }), /does not prove the next set/],
      ["naming another epoch", link(0, { certEpoch: 1n }), /epoch 1, checked with epoch 0/],
      [
        "carrying an ID that is not its key's",
        link(0, {
          entries: SETS[1]!.entries.map((v, i, all) => (i === all.length - 1 ? { ...v, id: new Uint8Array(32).fill(0xff) } : v)),
        }),
        /not its key's/,
      ],
    ] as const
    for (const [what, bad, why] of forged) {
      const client = await LightClient.open(config)
      if (what === "signed by the next set") client.acceptLink(0n, LINKS[0]!)
      const at = client.epoch
      expect(() => client.acceptLink(at, bad)).toThrow(why)
      expect({ what, epoch: client.epoch }).toEqual({ what, epoch: at })
    }
    // A signer beyond the set, beside a quorum of real signatures. (The
    // encoding carries one signature per signer, so this is also refused
    // as more signatures than signers in the set.)
    const claim: StateClaim = {
      height: L,
      blockId: new Uint8Array(32).fill(1),
      commitment: COMMITMENT_LTHASH,
      stateRoot: new Uint8Array(32).fill(0x33),
      nextSetHash: setHash(1n, SETS[1]!.entries),
    }
    const good = decodeExact(certify(0n, SETS[0]!, claim), (r) => readStateCertificate(r, L))
    const beyond = new Writer()
      .raw(
        encode((w) =>
          writeStateCertificate(w, {
            ...good,
            signers: good.signers | (1n << 9n),
            signatures: [...good.signatures, new Uint8Array(64)],
          })
        )
      )
      .seq(SETS[1]!.entries, writeValidatorEntry)
      .finish()
    const fresh = await LightClient.open(config)
    expect(() => fresh.acceptLink(0n, beyond)).toThrow(/outside the set|signers differ/)
    const client = await LightClient.open(config)
    expect(() => client.acceptLink(1n, LINKS[1]!)).toThrow(/expected 0/)
    // A node whose links stop short of its own epoch is refused.
    const short: (from: bigint) => Promise<EpochsPage> = async (from) => ({ from, epoch: 3n, links: [], next: null })
    await expect(client.sync(short)).rejects.toThrow(/links end at 0/)
  })

  test("the cache resumes from the newest epoch, and starts over if it is not this chain's", async () => {
    const cache = new MemorySetCache()
    const first = await LightClient.open(config, { cache })
    await first.sync(pages(LINKS))
    const calls: bigint[] = []
    const again = await LightClient.open(config, { cache })
    expect(again.epoch).toBe(3n)
    await again.sync(pages(LINKS, 2, calls))
    expect(calls).toEqual([3n])
    // A cache that does not start with genesis's set is ignored.
    const saved = cache.saved.get(toHex(chainId))!
    cache.saved.set(toHex(chainId), { epochs: [saved.epochs[2]!, ...saved.epochs.slice(1)] })
    expect((await LightClient.open(config, { cache })).epoch).toBe(0n)
    // So is one that does not decode.
    cache.saved.set(toHex(chainId), { epochs: [saved.epochs[0]!, "zz"] })
    expect((await LightClient.open(config, { cache })).epoch).toBe(0n)
  })
})

// ----- proofs -------------------------------------------------------------

function bit(path: Uint8Array, i: number): number {
  return ((path[i >> 3] as number) >> (7 - (i & 7))) & 1
}

/** gen.py's smt_subtree: the root of `list`'s subtree at `depth`. */
function subtree(list: { path: Uint8Array; e: Uint8Array }[], depth: number): Uint8Array {
  if (list.length === 0) return new Uint8Array(32)
  if (list.length === 1) return treeLeaf(list[0]!.path, list[0]!.e)
  return treeNode(
    subtree(list.filter((x) => bit(x.path, depth) === 0), depth + 1),
    subtree(list.filter((x) => bit(x.path, depth) === 1), depth + 1)
  )
}

/** gen.py's smt_prove: siblings from the root down, then the path's end. */
function prove(elements: Uint8Array[], key: Uint8Array): StateProof {
  const path = treePath(key)
  let current = elements.map((e) => ({ path: treePath(elementKey(e)!), e }))
  const siblings: Uint8Array[] = []
  while (current.length > 1) {
    const depth = siblings.length
    const b = bit(path, depth)
    siblings.push(subtree(current.filter((x) => bit(x.path, depth) !== b), depth + 1))
    current = current.filter((x) => bit(x.path, depth) === b)
  }
  return { siblings, terminal: current[0]?.e }
}

function proofHex(p: StateProof): string {
  const w = new Writer().seq(p.siblings, (x, s) => x.raw(s, 32))
  if (p.terminal === undefined) w.u8(0)
  else w.u8(1).bytes(p.terminal)
  return toHex(w.finish())
}

const staked = digest("validator-id", publicKeyOf(seed(50)))
const cheat = digest("validator-id", publicKeyOf(seed(51)))
const alice = digest("account-id", publicKeyOf(seed(40)))
const bob = digest("account-id", publicKeyOf(seed(41)))
const order1: OrderId = { height: 2005n, txIndex: 1, actionIndex: 0 }
const elements = [
  encode((w) => w.u8(1).raw(alice).u64(7n)),
  encode((w) => w.u8(2).raw(alice).u32(0).u64(900n).u64(100n)),
  encode((w) => w.u8(2).raw(bob).u32(1).u64(5n).u64(0n)),
  encode((w) => w.u8(4).u32(0).u64(order1.height).u32(order1.txIndex).u16(order1.actionIndex).raw(alice).u8(1).u64(6_500_000n).u64(1n)),
  // D-214: an agent of alice's (W4).
  agentElement(alice, publicKeyOf(seed(42)), { approval: 3n, expiresAt: 9_000n, nonce: 4n, name: "Laptop" }),
  // D-222: a validator operated by alice, bonded, unbonding, served; and a
  // caught one (M9).
  encode((w) => w.u8(6).raw(staked).raw(alice)),
  encode((w) => w.u8(7).raw(staked).u64(1_500n)),
  encode((w) => w.u8(8).raw(staked).u64(7_000n).u64(500n)),
  encode((w) => w.u8(10).raw(staked).u64(6_000n)),
  encode((w) => w.u8(9).raw(cheat).u64(1n).u64(2n).u64(10n).u64(6_000n).u64(1_000n).u32(600_000_000).u64(600n)),
]
const root = treeRoot(elements)
const HEIGHT = 2010n

function entryOf(key: Uint8Array) {
  const p = prove(elements, key)
  const present = p.terminal !== undefined && toHex(elementKey(p.terminal)!) === toHex(key)
  return { key: toHex(key), element: present ? toHex(p.terminal!) : null, proof: proofHex(p) }
}

function certificateAt(epoch = 2, height = HEIGHT, stateRoot = root, commitment = COMMITMENT_TREE): string {
  const claim: StateClaim = {
    height,
    blockId: new Uint8Array(32).fill(9),
    commitment,
    stateRoot,
    nextSetHash: undefined,
  }
  return toHex(certify(BigInt(epoch), SETS[epoch]!, claim))
}

function accountAnswer(account: Uint8Array): AccountProof {
  return {
    height: HEIGHT,
    blockId: "09".repeat(32),
    epoch: 2n,
    root: toHex(root),
    certificate: certificateAt(),
    account: toHex(account),
    nonce: { ...entryOf(nonceKey(account)), value: account === alice ? 7n : 0n },
    balances: [0, 1].map((asset) => {
      const e = entryOf(balanceKey(account, asset))
      const known: Record<string, [bigint, bigint]> = { [`${toHex(alice)}0`]: [900n, 100n], [`${toHex(bob)}1`]: [5n, 0n] }
      const [available, locked] = known[`${toHex(account)}${asset}`] ?? [0n, 0n]
      return { ...e, asset, available, locked }
    }),
  }
}

async function synced(): Promise<LightClient> {
  const client = await LightClient.open(config)
  await client.sync(pages(LINKS))
  return client
}

describe("state proofs (D-197, D-205)", () => {
  test("an account's nonce and balances, present and absent, verify", async () => {
    const client = await synced()
    expect(client.verifyAccount(accountAnswer(alice), alice)).toEqual({
      height: HEIGHT,
      epoch: 2n,
      nonce: 7n,
      balances: [
        { asset: 0, available: 900n, locked: 100n },
        { asset: 1, available: 0n, locked: 0n },
      ],
    })
    const bobs = client.verifyAccount(accountAnswer(bob), bob)
    expect(bobs.nonce).toBe(0n)
    expect(bobs.balances[1]).toEqual({ asset: 1, available: 5n, locked: 0n })
  })

  test("a lie anywhere is refused", async () => {
    const client = await synced()
    const good = accountAnswer(alice)
    const lies: [string, AccountProof, RegExp][] = [
      ["a balance shown higher", { ...good, balances: [{ ...good.balances[0]!, available: 901n }, good.balances[1]!] }, /shown/],
      ["a nonce shown lower", { ...good, nonce: { ...good.nonce, value: 6n } }, /nonce shown/],
      ["an element changed", { ...good, nonce: { ...good.nonce, element: toHex(encode((w) => w.u8(1).raw(alice).u64(8n))) } }, /not the one proven/],
      ["a present balance hidden", { ...good, balances: [{ ...good.balances[0]!, element: null, available: 0n, locked: 0n }, good.balances[1]!] }, /not the one proven/],
      ["a balance left out", { ...good, balances: [good.balances[0]!] }, /one balance per asset/],
      ["another account's proof", { ...good, nonce: { ...accountAnswer(bob).nonce, value: 0n } }, /another key/],
      ["another root", { ...good, root: "00".repeat(32) }, /not what its certificate names/],
      ["a certificate over another root", { ...good, certificate: certificateAt(2, HEIGHT, new Uint8Array(32)), root: "00".repeat(32) }, /proof does not reach/],
      ["a superseded set's certificate", { ...good, epoch: 1n, certificate: certificateAt(1) }, /not in epoch 1/],
      ["a commitment 1 certificate", { ...good, certificate: certificateAt(2, HEIGHT, root, COMMITMENT_LTHASH) }, /not a commitment 2/],
      ["a certificate of an epoch not synced", { ...good, epoch: 5n }, /sync first/],
    ]
    for (const [what, answer, why] of lies) {
      expect({ what, error: (() => { try { client.verifyAccount(answer, alice); return "verified" } catch (e) { return e instanceof Refused ? "refused" : String(e) } })() }).toEqual({ what, error: "refused" })
      expect(() => client.verifyAccount(answer, alice)).toThrow(why)
    }
    // A flipped sibling.
    const proof = good.balances[0]!.proof
    const flipped = proof.slice(0, 8) + (proof[8] === "0" ? "1" : "0") + proof.slice(9)
    expect(() => client.verifyAccount({ ...good, balances: [{ ...good.balances[0]!, proof: flipped }, good.balances[1]!] }, alice)).toThrow(/root/)
    // Without the links, epoch 2's set is unknown.
    const fresh = await LightClient.open(config)
    expect(() => fresh.verifyAccount(good, alice)).toThrow(/sync first/)
  })

  test("an order by ID, resting or absent; a changed order refused", async () => {
    const client = await synced()
    const answer = (id: OrderId, resting: OrderProof["resting"]): OrderProof => ({
      height: HEIGHT,
      blockId: "09".repeat(32),
      epoch: 2n,
      root: toHex(root),
      certificate: certificateAt(),
      ...entryOf(orderKey(0, id)),
      market: 0,
      order: id,
      resting,
    })
    const shown = { owner: toHex(alice), side: "ask" as const, price: 6_500_000n, remaining: 1n }
    const verified = client.verifyOrder(answer(order1, shown), 0, order1)
    expect(verified.resting?.remaining).toBe(1n)
    expect(toHex(verified.resting!.owner)).toBe(toHex(alice))
    const missing: OrderId = { height: 2006n, txIndex: 0, actionIndex: 0 }
    expect(client.verifyOrder(answer(missing, null), 0, missing).resting).toBeNull()
    expect(() => client.verifyOrder(answer(order1, { ...shown, remaining: 2n }), 0, order1)).toThrow(/order shown/)
    expect(() => client.verifyOrder(answer(order1, null), 0, order1)).toThrow(/order shown/)
    expect(() => client.verifyOrder(answer(order1, shown), 0, missing)).toThrow(/another order/)
  })
})

test("D-214: an agent's record, present or absent, verifies; a changed one is refused", async () => {
  const client = await synced()
  const laptop = publicKeyOf(seed(42))
  const other = publicKeyOf(seed(43))
  const answer = (agent: Uint8Array, record: AgentProof["record"]): AgentProof => ({
    height: HEIGHT,
    blockId: "09".repeat(32),
    epoch: 2n,
    root: toHex(root),
    certificate: certificateAt(),
    ...entryOf(agentKey(alice, agent)),
    account: toHex(alice),
    agent: toHex(agent),
    record,
  })
  const shown = { approval: 3n, expiresAt: 9_000n, nonce: 4n, name: "Laptop" }
  expect(client.verifyAgent(answer(laptop, shown), alice, laptop)).toEqual({
    height: HEIGHT,
    epoch: 2n,
    record: shown,
  })
  expect(client.verifyAgent(answer(other, null), alice, other).record).toBeNull()
  for (const lie of [
    { ...shown, nonce: 5n },
    { ...shown, expiresAt: 9_001n },
    { ...shown, approval: 2n },
    { ...shown, name: "Phone" },
  ]) {
    expect(() => client.verifyAgent(answer(laptop, lie), alice, laptop)).toThrow(/agent shown/)
  }
  // A present agent hidden, an absent one invented, another agent's answer.
  expect(() => client.verifyAgent(answer(laptop, null), alice, laptop)).toThrow(/agent shown/)
  expect(() => client.verifyAgent(answer(other, shown), alice, other)).toThrow(/agent shown/)
  expect(() => client.verifyAgent(answer(laptop, shown), alice, other)).toThrow(/another agent/)
  expect(() => client.verifyAgent(answer(laptop, shown), bob, laptop)).toThrow(/another agent/)
})

test("D-222: a validator's stake, present and absent, verifies; a changed one is refused", async () => {
  const client = await synced()
  const answer = (v: Uint8Array, shown: { operator: string | null; bonded: bigint; servedUntil: bigint }, times: bigint[], amounts: bigint[]): ValidatorProof => ({
    height: HEIGHT,
    blockId: "09".repeat(32),
    epoch: 2n,
    root: toHex(root),
    certificate: certificateAt(),
    validator: toHex(v),
    registration: { ...entryOf(validatorKey(0x06, v)), operator: shown.operator },
    bond: { ...entryOf(validatorKey(0x07, v)), bonded: shown.bonded },
    caught: entryOf(validatorKey(0x09, v)),
    served: { ...entryOf(validatorKey(0x0a, v)), servedUntil: shown.servedUntil },
    unbonding: times.map((t, i) => ({ ...entryOf(unbondingKey(v, t)), requestedAt: t, amount: amounts[i] ?? 0n })),
  })
  const truth = { operator: toHex(alice), bonded: 1_500n, servedUntil: 6_000n }
  const stake = client.verifyStake(answer(staked, truth, [7_000n, 7_001n], [500n, 0n]), staked, [7_000n, 7_001n])
  expect(stake).toMatchObject({ height: HEIGHT, epoch: 2n, bonded: 1_500n, servedUntil: 6_000n, caught: null })
  expect(toHex(stake.operator!)).toBe(toHex(alice))
  expect(stake.unbonding).toEqual([
    { requestedAt: 7_000n, amount: 500n },
    { requestedAt: 7_001n, amount: 0n },
  ])
  const none = { operator: null, bonded: 0n, servedUntil: 0n }
  const caught = client.verifyStake(answer(cheat, none, [], []), cheat).caught
  expect(caught).toEqual({ epoch: 1n, power: 2n, total: 10n, offenceTime: 6_000n, base: 1_000n, ratePpb: 600_000_000, slashed: 600n })
  for (const lie of [
    { ...truth, operator: toHex(bob) },
    { ...truth, operator: null },
    { ...truth, bonded: 1_501n },
    { ...truth, servedUntil: 0n },
  ]) {
    expect(() => client.verifyStake(answer(staked, lie, [], []), staked)).toThrow(Refused)
  }
  expect(() => client.verifyStake(answer(staked, truth, [7_000n], [499n]), staked, [7_000n])).toThrow(/unbonding funds shown/)
  expect(() => client.verifyStake(answer(staked, truth, [7_000n], [500n]), staked, [7_001n])).toThrow(/times are not/)
  expect(() => client.verifyStake(answer(staked, truth, [7_000n], [500n]), staked, [])).toThrow(/one answer per/)
  expect(() => client.verifyStake(answer(staked, truth, [], []), cheat)).toThrow(/another validator/)
  // Another validator's element under this one's key does not prove.
  const swapped = answer(staked, truth, [], [])
  const other = { ...swapped, bond: { ...entryOf(validatorKey(0x07, cheat)), bonded: 1_500n } }
  expect(() => client.verifyStake(other, staked)).toThrow(Refused)
})

test("a leaf and a node are the definition's", () => {
  // treeRoot of two elements is node(leaf, leaf) in path order.
  const [x, y] = [elements[0]!, elements[1]!]
  const [px, py] = [treePath(elementKey(x)!), treePath(elementKey(y)!)]
  const lx = treeLeaf(px, x)
  const ly = treeLeaf(py, y)
  const ordered = bit(px, 0) === 0 ? treeNode(lx, ly) : treeNode(ly, lx)
  if (bit(px, 0) !== bit(py, 0)) expect(toHex(treeRoot([x, y]))).toBe(toHex(ordered))
})
