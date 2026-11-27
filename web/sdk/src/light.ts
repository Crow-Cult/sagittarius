/**
 * The light client (M8, E8.5, D-197, D-198): what a browser verifies itself.
 *
 * It trusts the genesis configuration and nothing else. From epoch 0's set
 * it follows D-171's epoch links in order, each a boundary certificate of
 * the set it already holds naming the hash of the next set, and keeps the
 * sets it verified in a [`SetCache`] (IndexedDB in the browser), so a
 * returning browser fetches only the links after its newest epoch. With the
 * set of a proof's epoch it checks the commitment 2 certificate (D-203) and
 * every proof against the certified root (D-202), and returns the values the
 * proven elements hold, never the node's rendering of them.
 *
 * Anything that does not verify throws [`Refused`]: the node that served it
 * lied or is broken, and the screens say so (E8.6, D-199).
 */
import { DecodeError, Writer, decodeExact } from "./codec.ts"
import {
  COMMITMENT_LTHASH,
  COMMITMENT_TREE,
  CertificateError,
  type StateClaim,
  type ValidatorEntry,
  type ValidatorSet,
  readEpochLink,
  readStateCertificate,
  readValidatorEntries,
  setHash,
  validatorSet,
  verifyCertificate,
  writeValidatorEntry,
} from "./certificate.ts"
import type {
  AccountProof,
  AgentProof,
  CertifiedAnswer,
  EpochsPage,
  OrderProof,
  ProvenEntry,
  ValidatorProof,
} from "./client.ts"
import { type CaughtRecord, readStakeElement } from "./stake.ts"
import { type Genesis, parseGenesis } from "./genesis.ts"
import { equalBytes, fromHex, toHex } from "./hex.ts"
import type { OrderId, Side } from "./orderbook.ts"
import {
  ProofError,
  agentKey,
  balanceKey,
  decodeStateProof,
  nonceKey,
  orderKey,
  unbondingKey,
  validatorKey,
  verifyStateProof,
} from "./tree.ts"
import { type AgentRecord, readAgentElement } from "./wallet.ts"

/** What a node sent did not verify. */
export class Refused extends Error {
  override name = "Refused"
}

/** The verified sets of one chain, as a cache keeps them. */
export interface CachedSets {
  /** Epoch `i`'s entries, canonical `Vec<ValidatorEntry>` in hex. */
  readonly epochs: readonly string[]
}

/** Where verified sets persist between visits (D-198). */
export interface SetCache {
  load(chainId: string): Promise<CachedSets | undefined>
  save(chainId: string, sets: CachedSets): Promise<void>
}

/** A cache that lives as long as the page; for tests and tools. */
export class MemorySetCache implements SetCache {
  readonly saved = new Map<string, CachedSets>()

  async load(chainId: string): Promise<CachedSets | undefined> {
    return this.saved.get(chainId)
  }

  async save(chainId: string, sets: CachedSets): Promise<void> {
    this.saved.set(chainId, sets)
  }
}

/** The browser's cache: one IndexedDB store, one record per chain. */
export class IndexedDbSetCache implements SetCache {
  constructor(
    private readonly name = "sagittarius-light-client",
    private readonly factory: IDBFactory = globalThis.indexedDB
  ) {}

  private open(): Promise<IDBDatabase> {
    return new Promise((resolve, reject) => {
      const request = this.factory.open(this.name, 1)
      request.onupgradeneeded = () => request.result.createObjectStore("sets")
      request.onsuccess = () => resolve(request.result)
      request.onerror = () => reject(request.error)
    })
  }

  private async run<T>(mode: IDBTransactionMode, act: (s: IDBObjectStore) => IDBRequest<T>): Promise<T> {
    const db = await this.open()
    try {
      return await new Promise<T>((resolve, reject) => {
        const request = act(db.transaction("sets", mode).objectStore("sets"))
        request.onsuccess = () => resolve(request.result)
        request.onerror = () => reject(request.error)
      })
    } finally {
      db.close()
    }
  }

  async load(chainId: string): Promise<CachedSets | undefined> {
    const value = await this.run("readonly", (s) => s.get(chainId))
    const epochs = (value as { epochs?: unknown } | undefined)?.epochs
    return Array.isArray(epochs) && epochs.every((e) => typeof e === "string")
      ? { epochs }
      : undefined
  }

  async save(chainId: string, sets: CachedSets): Promise<void> {
    await this.run("readwrite", (s) => s.put({ epochs: [...sets.epochs] }, chainId))
  }
}

export interface VerifiedAccount {
  readonly height: bigint
  readonly epoch: bigint
  readonly nonce: bigint
  readonly balances: readonly { readonly asset: number; readonly available: bigint; readonly locked: bigint }[]
}

/** D-222: a validator's stake at a certified height, from the proven elements. */
export interface VerifiedStake {
  readonly height: bigint
  readonly epoch: bigint
  readonly operator: Uint8Array | null
  readonly bonded: bigint
  readonly caught: CaughtRecord | null
  readonly servedUntil: bigint
  /** The unbonding funds asked at each time asked about; 0 where none. */
  readonly unbonding: readonly { readonly requestedAt: bigint; readonly amount: bigint }[]
}

/** D-214: an agent's record, or its absence, at a certified height. */
export interface VerifiedAgent {
  readonly height: bigint
  readonly epoch: bigint
  readonly record: AgentRecord | null
}

export interface VerifiedOrder {
  readonly height: bigint
  readonly epoch: bigint
  readonly market: number
  readonly order: OrderId
  readonly resting: {
    readonly owner: Uint8Array
    readonly side: Side
    readonly price: bigint
    readonly remaining: bigint
  } | null
}

function u64At(bytes: Uint8Array, at: number): bigint {
  return new DataView(bytes.buffer, bytes.byteOffset + at, 8).getBigUint64(0)
}

function hex(text: string, what: string): Uint8Array {
  try {
    return fromHex(text)
  } catch {
    throw new Refused(`${what} is not hex`)
  }
}

function encodeEntries(entries: readonly ValidatorEntry[]): string {
  return toHex(new Writer().seq(entries, writeValidatorEntry).finish())
}

export class LightClient {
  private readonly sets: ValidatorSet[]

  private constructor(
    readonly genesis: Genesis,
    private readonly cache: SetCache | undefined,
    sets: ValidatorSet[]
  ) {
    this.sets = sets
  }

  /**
   * A light client for the chain `config` defines. `chainId`, when given,
   * must be the configuration's (the app's `/api/chain`); `cache` resumes
   * from the sets verified on an earlier visit.
   */
  static async open(config: Uint8Array, options: { chainId?: string; cache?: SetCache } = {}): Promise<LightClient> {
    const genesis = parseGenesis(config)
    const id = toHex(genesis.context.chainId)
    if (options.chainId !== undefined && options.chainId !== id) {
      throw new Refused("the genesis configuration is not this chain's")
    }
    const sets = [validatorSet(0n, genesis.validators)]
    const cached = await options.cache?.load(id)
    // The cache was verified when written; read it back as sets, and start
    // over from genesis if it does not begin with genesis's set.
    if (cached !== undefined && cached.epochs[0] === encodeEntries(genesis.validators)) {
      try {
        cached.epochs.slice(1).forEach((hexEntries, i) => {
          const entries = decodeExact(fromHex(hexEntries), readValidatorEntries)
          sets.push(validatorSet(BigInt(i + 1), entries))
        })
      } catch {
        sets.length = 1
      }
    }
    return new LightClient(genesis, options.cache, sets)
  }

  get chainId(): string {
    return toHex(this.genesis.context.chainId)
  }

  /** The newest epoch whose set is verified. */
  get epoch(): bigint {
    return BigInt(this.sets.length - 1)
  }

  setOf(epoch: bigint): ValidatorSet | undefined {
    return epoch >= 0n && epoch < BigInt(this.sets.length) ? this.sets[Number(epoch)] : undefined
  }

  private epochOf(height: bigint): bigint {
    const length = this.genesis.epochLength
    return length === undefined || height === 0n ? 0n : (height - 1n) / length
  }

  /**
   * D-171: verifies the link that closes `epoch`, the newest verified, and
   * adds the next set: a commitment 1 certificate of `epoch`'s set at its
   * boundary naming the hash of the set the link carries.
   */
  acceptLink(epoch: bigint, link: Uint8Array): ValidatorSet {
    if (epoch !== this.epoch) throw new Refused(`a link for epoch ${epoch}, expected ${this.epoch}`)
    const length = this.genesis.epochLength
    if (length === undefined) throw new Refused("this chain has no epochs")
    const set = this.setOf(epoch) as ValidatorSet
    const next = epoch + 1n
    let parsed: ReturnType<typeof readEpochLink>
    try {
      parsed = decodeExact(link, (r) => readEpochLink(r, length))
    } catch (e) {
      throw new Refused(`epoch ${epoch}'s link does not decode: ${(e as Error).message}`)
    }
    let claim: StateClaim
    try {
      claim = verifyCertificate(this.genesis.context, set, parsed.certificate)
    } catch (e) {
      throw new Refused(`epoch ${epoch}'s link: ${(e as Error).message}`)
    }
    if (
      claim.commitment !== COMMITMENT_LTHASH ||
      claim.height !== next * length ||
      claim.nextSetHash === undefined ||
      !equalBytes(claim.nextSetHash, setHash(next, parsed.validators))
    ) {
      throw new Refused(`epoch ${epoch}'s link does not prove the next set`)
    }
    let nextSet: ValidatorSet
    try {
      nextSet = validatorSet(next, parsed.validators)
    } catch (e) {
      throw new Refused(`epoch ${next}'s set: ${(e as Error).message}`)
    }
    this.sets.push(nextSet)
    return nextSet
  }

  /** The sync under way: another waits for it, then looks again. */
  private syncing: Promise<bigint> | undefined

  /**
   * Follows the links from the newest verified epoch to the node's, a page
   * at a time, and saves the sets verified. Returns the newest epoch.
   * Syncs asked for at once run one after another (W4.7): two pages
   * fetched for the same epoch are never both taken.
   */
  async sync(fetchPage: (from: bigint) => Promise<EpochsPage>): Promise<bigint> {
    while (this.syncing) {
      try {
        await this.syncing
      } catch {
        // Its caller sees its refusal; this one looks for itself.
      }
    }
    const run = this.follow(fetchPage)
    this.syncing = run
    try {
      return await run
    } finally {
      if (this.syncing === run) this.syncing = undefined
    }
  }

  private async follow(fetchPage: (from: bigint) => Promise<EpochsPage>): Promise<bigint> {
    try {
      for (;;) {
        const page = await fetchPage(this.epoch)
        if (page.from !== this.epoch) throw new Refused(`a page from epoch ${page.from}, asked ${this.epoch}`)
        for (const link of page.links) this.acceptLink(link.epoch, hex(link.link, "a link"))
        if (page.next === null) {
          if (page.epoch !== this.epoch) {
            throw new Refused(`the node is in epoch ${page.epoch} but its links end at ${this.epoch}`)
          }
          return this.epoch
        }
        if (page.links.length === 0) throw new Refused("a page with no links and more to come")
      }
    } finally {
      await this.cache?.save(this.chainId, {
        epochs: this.sets.map((s) => encodeEntries(s.entries)),
      })
    }
  }

  /** The certificate an answer names, checked under its epoch's set. */
  private certified(answer: CertifiedAnswer): Uint8Array {
    const set = this.setOf(answer.epoch)
    if (set === undefined) throw new Refused(`epoch ${answer.epoch}'s set is not verified yet: sync first`)
    let claim: StateClaim
    try {
      const cert = decodeExact(hex(answer.certificate, "the certificate"), (r) =>
        readStateCertificate(r, this.genesis.epochLength)
      )
      claim = verifyCertificate(this.genesis.context, set, cert)
    } catch (e) {
      if (e instanceof Refused) throw e
      if (e instanceof CertificateError || e instanceof DecodeError) {
        throw new Refused(`the certificate: ${e.message}`)
      }
      throw e
    }
    // A set certifies only its own epoch's heights: an older set's
    // certificate for a later height is refused (D-198).
    if (claim.commitment !== COMMITMENT_TREE) throw new Refused("not a commitment 2 certificate")
    if (this.epochOf(claim.height) !== answer.epoch) {
      throw new Refused(`height ${claim.height} is not in epoch ${answer.epoch}`)
    }
    if (claim.height !== answer.height || toHex(claim.stateRoot) !== answer.root || toHex(claim.blockId) !== answer.blockId) {
      throw new Refused("the answer is not what its certificate names")
    }
    return claim.stateRoot
  }

  /** One entry: its key as expected, its proof against `root`. */
  private proven(root: Uint8Array, entry: ProvenEntry, key: Uint8Array, what: string): Uint8Array | undefined {
    if (entry.key !== toHex(key)) throw new Refused(`${what}: another key`)
    let element: Uint8Array | undefined
    try {
      element = verifyStateProof(root, key, decodeStateProof(hex(entry.proof, what)))
    } catch (e) {
      if (e instanceof ProofError || e instanceof DecodeError) throw new Refused(`${what}: ${e.message}`)
      throw e
    }
    if ((element === undefined ? null : toHex(element)) !== entry.element) {
      throw new Refused(`${what}: the element shown is not the one proven`)
    }
    return element
  }

  /**
   * An account's nonce and its balance of every genesis asset, verified;
   * the values are the proven elements'. Throws [`Refused`].
   */
  verifyAccount(answer: AccountProof, account: Uint8Array): VerifiedAccount {
    const root = this.certified(answer)
    if (answer.account !== toHex(account)) throw new Refused("another account")
    const nonceElement = this.proven(root, answer.nonce, nonceKey(account), "the nonce")
    const nonce = nonceElement === undefined ? 0n : u64At(nonceElement, 33)
    if (answer.nonce.value !== nonce) throw new Refused("the nonce shown is not the one proven")
    const assets = this.genesis.exchange?.assets ?? []
    if (answer.balances.length !== assets.length) throw new Refused("not one balance per asset")
    const balances = assets.map((asset, i) => {
      const entry = answer.balances[i] as AccountProof["balances"][number]
      if (entry.asset !== asset.id) throw new Refused("the balances are not the genesis assets")
      const element = this.proven(root, entry, balanceKey(account, asset.id), `the ${asset.symbol} balance`)
      const available = element === undefined ? 0n : u64At(element, 37)
      const locked = element === undefined ? 0n : u64At(element, 45)
      if (entry.available !== available || entry.locked !== locked) {
        throw new Refused(`the ${asset.symbol} balance shown is not the one proven`)
      }
      return { asset: asset.id, available, locked }
    })
    return { height: answer.height, epoch: answer.epoch, nonce, balances }
  }

  /**
   * D-214: an agent's record for a wallet account, verified present (its
   * approval, expiry, nonce and name) or absent. Throws [`Refused`].
   */
  verifyAgent(answer: AgentProof, account: Uint8Array, agent: Uint8Array): VerifiedAgent {
    const root = this.certified(answer)
    if (answer.account !== toHex(account) || answer.agent !== toHex(agent)) {
      throw new Refused("another agent")
    }
    const element = this.proven(root, answer, agentKey(account, agent), "the agent")
    let record: AgentRecord | null = null
    if (element !== undefined) {
      try {
        record = readAgentElement(element).record
      } catch {
        throw new Refused("the agent: not an agent record")
      }
    }
    const shown = answer.record
    if (
      (shown === null) !== (record === null) ||
      (shown !== null &&
        record !== null &&
        (shown.approval !== record.approval ||
          shown.expiresAt !== record.expiresAt ||
          shown.nonce !== record.nonce ||
          shown.name !== record.name))
    ) {
      throw new Refused("the agent shown is not the one proven")
    }
    return { height: answer.height, epoch: answer.epoch, record }
  }

  /**
   * D-222: a validator's registration, bond, offence, served-until and the
   * unbonding funds asked at `unbonding`, verified; the values are the
   * proven elements'. Throws [`Refused`].
   */
  verifyStake(answer: ValidatorProof, validator: Uint8Array, unbonding: readonly bigint[] = []): VerifiedStake {
    const root = this.certified(answer)
    if (answer.validator !== toHex(validator)) throw new Refused("another validator")
    const read = (entry: ProvenEntry, key: Uint8Array, what: string, kind: string) => {
      const element = this.proven(root, entry, key, what)
      if (element === undefined) return undefined
      let stake
      try {
        stake = readStakeElement(element)
      } catch {
        throw new Refused(`${what}: not a stake element`)
      }
      if (stake.kind !== kind || !equalBytes(stake.validator, validator)) {
        throw new Refused(`${what}: another element`)
      }
      return stake
    }
    const registration = read(answer.registration, validatorKey(0x06, validator), "the registration", "registration")
    const operator = registration?.kind === "registration" ? registration.operator : null
    if (answer.registration.operator !== (operator === null ? null : toHex(operator))) {
      throw new Refused("the operator shown is not the one proven")
    }
    const bond = read(answer.bond, validatorKey(0x07, validator), "the bond", "bond")
    const bonded = bond?.kind === "bond" ? bond.bonded : 0n
    if (answer.bond.bonded !== bonded) throw new Refused("the bond shown is not the one proven")
    const caughtElement = read(answer.caught, validatorKey(0x09, validator), "the offence", "caught")
    const caught = caughtElement?.kind === "caught" ? caughtElement.record : null
    const served = read(answer.served, validatorKey(0x0a, validator), "served-until", "served")
    const servedUntil = served?.kind === "served" ? served.servedUntil : 0n
    if (answer.served.servedUntil !== servedUntil) throw new Refused("served-until shown is not the one proven")
    if (answer.unbonding.length !== unbonding.length) throw new Refused("not one answer per unbonding time")
    const funds = unbonding.map((at, i) => {
      const entry = answer.unbonding[i] as ValidatorProof["unbonding"][number]
      if (entry.requestedAt !== at) throw new Refused("the unbonding times are not the ones asked")
      const element = read(entry, unbondingKey(validator, at), "unbonding funds", "unbonding")
      const amount = element?.kind === "unbonding" ? element.amount : 0n
      if (entry.amount !== amount) throw new Refused("the unbonding funds shown are not the ones proven")
      return { requestedAt: at, amount }
    })
    return { height: answer.height, epoch: answer.epoch, operator, bonded, caught, servedUntil, unbonding: funds }
  }

  /** An order by its market and ID, verified present or absent. */
  verifyOrder(answer: OrderProof, market: number, id: OrderId): VerifiedOrder {
    const root = this.certified(answer)
    if (answer.market !== market || answer.order.height !== id.height || answer.order.txIndex !== id.txIndex || answer.order.actionIndex !== id.actionIndex) {
      throw new Refused("another order")
    }
    const element = this.proven(root, answer, orderKey(market, id), "the order")
    const resting =
      element === undefined
        ? null
        : {
            owner: element.slice(19, 51),
            side: (element[51] === 0 ? "bid" : "ask") as Side,
            price: u64At(element, 52),
            remaining: u64At(element, 60),
          }
    const shown = answer.resting
    if (
      (shown === null) !== (resting === null) ||
      (shown !== null &&
        resting !== null &&
        (shown.owner !== toHex(resting.owner) ||
          shown.side !== resting.side ||
          shown.price !== resting.price ||
          shown.remaining !== resting.remaining))
    ) {
      throw new Refused("the order shown is not the one proven")
    }
    return { height: answer.height, epoch: answer.epoch, market, order: id, resting }
  }
}
