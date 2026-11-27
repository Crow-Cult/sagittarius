/**
 * A typed client for a node's HTTP API (crates/node/src/api.rs), through the
 * web app's proxy (D-180) or, for tools, a node directly. Numbers are read
 * exactly (`json.ts`); amounts, prices, sizes, nonces and heights are
 * `bigint`, IDs and counts that fit a u32 are `number`. A transaction's
 * receipt is decoded from its canonical bytes (`decodeReceipt`), not from its
 * JSON rendering.
 */
import { fromHex, toHex } from "./hex.ts"
import { type Json, parseJson } from "./json.ts"
import {
  type Asset,
  type Market,
  type OrderId,
  type Receipt,
  type Side,
  decodeReceipt,
} from "./orderbook.ts"
import { type Transaction, encodeTransaction } from "./transaction.ts"

/** An answer the client cannot use: an HTTP error, or a body of the wrong shape. */
export class NodeApiError extends Error {
  override name = "NodeApiError"
  constructor(
    message: string,
    readonly status: number,
    readonly body?: Json
  ) {
    super(message)
  }
}

/** Every order-book read is stamped with what it reflects (D-131). */
export interface Stamp {
  /** The executed height the answer reflects. */
  readonly height: bigint
  readonly stateRoot: string | null
  /** The highest certified height. */
  readonly certified: bigint
}

export interface NodeStatus {
  readonly started: boolean
  readonly view: bigint
  readonly committed: bigint
  readonly applied: bigint
  readonly certified: bigint
  readonly epoch: bigint
  readonly halted: boolean
  readonly follower: boolean
  readonly peersConnected: number
  readonly nextLeader: string | null
}

export interface MarketsView extends Stamp {
  readonly assets: readonly Asset[]
  readonly markets: readonly Market[]
}

/** A price level: price in ticks, size in lots. */
export interface Level {
  readonly price: bigint
  readonly lots: bigint
}

export interface BookView extends Stamp {
  readonly market: number
  /** Best first. */
  readonly bids: readonly Level[]
  readonly asks: readonly Level[]
}

export interface Trade {
  readonly cursor: string
  readonly market: number
  readonly taker: string
  readonly takerSide: Side
  readonly maker: string
  readonly makerOrder: OrderId
  readonly price: bigint
  readonly size: bigint
  readonly takerFee: bigint
  readonly makerFee: bigint
  /** The block's time in milliseconds; `null` before protocol version 2. */
  readonly time: bigint | null
}

export interface TradesPage extends Stamp {
  readonly trades: readonly Trade[]
  /** The cursor to ask after next; `null` when there is nothing yet. */
  readonly next: string | null
  /** Fills older than the log keeps were skipped (D-134). */
  readonly truncated: boolean
}

export interface Balance {
  readonly asset: number
  readonly available: bigint
  readonly locked: bigint
}

/** D-214: an agent key of a wallet account, as `/account/{id}` lists it. */
export interface AgentView {
  readonly key: string
  readonly name: string
  /** The wallet nonce of its approval. */
  readonly approval: bigint
  /** Block time (ms) from which it no longer acts. */
  readonly expiresAt: bigint
  /** Its next nonce. */
  readonly nonce: bigint
}

export interface AccountView extends Stamp {
  readonly account: string
  readonly nonce: bigint
  readonly openOrders: number
  readonly balances: readonly Balance[]
  /** A wallet account's agents (D-214); none for a key account or before version 4. */
  readonly agents: readonly AgentView[]
}

export interface RestingOrder {
  readonly order: OrderId
  readonly market: number
  readonly side: Side
  readonly owner: string
  readonly price: bigint
  /** Lots still resting. */
  readonly remaining: bigint
}

export interface OrdersPage extends Stamp {
  readonly orders: readonly RestingOrder[]
  readonly next: OrderId | null
}

export type TxStatus =
  | { readonly status: "unknown" }
  | { readonly status: "pending" | "in_flight" }
  | {
      readonly status: "committed"
      readonly height: bigint
      readonly time: bigint | null
      readonly receipt: Receipt
    }

export interface Submitted {
  readonly id: string
  /** `known`: the node already had it. */
  readonly status: "admitted" | "known"
}

/** D-205: one entry of a proof answer, in canonical hex, as the node sent it. */
export interface ProvenEntry {
  readonly key: string
  readonly element: string | null
  readonly proof: string
}

/** What every proof answer is certified by (D-205). */
export interface CertifiedAnswer {
  readonly height: bigint
  readonly blockId: string
  readonly epoch: bigint
  readonly root: string
  readonly certificate: string
}

export interface AccountProof extends CertifiedAnswer {
  readonly account: string
  readonly nonce: ProvenEntry & { readonly value: bigint }
  readonly balances: readonly (ProvenEntry & {
    readonly asset: number
    readonly available: bigint
    readonly locked: bigint
  })[]
}

export interface OrderProof extends CertifiedAnswer, ProvenEntry {
  readonly market: number
  readonly order: OrderId
  readonly resting: {
    readonly owner: string
    readonly side: Side
    readonly price: bigint
    readonly remaining: bigint
  } | null
}

/** D-214: an agent's record for an account, proven present or absent. */
export interface AgentProof extends CertifiedAnswer, ProvenEntry {
  readonly account: string
  readonly agent: string
  readonly record: {
    readonly approval: bigint
    readonly expiresAt: bigint
    readonly nonce: bigint
    readonly name: string
  } | null
}

/** D-222: `GET /validator/{id}`, from the executed state. */
export interface ValidatorView {
  readonly validator: string
  readonly operator: string | null
  readonly bonded: bigint
  readonly unbonding: readonly { readonly requestedAt: bigint; readonly amount: bigint; readonly releasesAt: bigint }[]
  readonly servedUntil: bigint
  /** In the executed epoch's set, and in the pending one. */
  readonly member: boolean
  readonly pending: boolean
  readonly caught: {
    readonly epoch: bigint
    readonly power: bigint
    readonly total: bigint
    readonly offenceTime: bigint
    readonly base: bigint
    readonly ratePpb: number
    readonly slashed: bigint
    readonly frozenUntil: bigint | null
  } | null
  readonly bondAsset: number
  readonly minBond: bigint
  /** The latest executed block's time. */
  readonly time: bigint
}

/**
 * D-222: a validator's registration, bond, offence and served-until, and
 * the unbonding funds asked at each time asked about, each proven present
 * or absent.
 */
export interface ValidatorProof extends CertifiedAnswer {
  readonly validator: string
  readonly registration: ProvenEntry & { readonly operator: string | null }
  readonly bond: ProvenEntry & { readonly bonded: bigint }
  readonly caught: ProvenEntry
  readonly served: ProvenEntry & { readonly servedUntil: bigint }
  readonly unbonding: readonly (ProvenEntry & { readonly requestedAt: bigint; readonly amount: bigint })[]
}

/** D-205: a page of D-171's epoch links, from `from`. */
export interface EpochsPage {
  readonly from: bigint
  /** The node's epoch. */
  readonly epoch: bigint
  readonly links: readonly { readonly epoch: bigint; readonly link: string }[]
  readonly next: bigint | null
}

// ----- field readers ---------------------------------------------------------

type Obj = { readonly [key: string]: Json }

function shape(message: string, body: Json): never {
  throw new NodeApiError(`unexpected answer: ${message}`, 200, body)
}

function obj(v: Json, what: string): Obj {
  return typeof v === "object" && v !== null && !Array.isArray(v)
    ? v
    : shape(`${what} is not an object`, v)
}

function arr(v: Json | undefined, what: string): readonly Json[] {
  return Array.isArray(v) ? v : shape(`${what} is not a list`, v ?? null)
}

function int(o: Obj, key: string): bigint {
  const v = o[key]
  return typeof v === "bigint" && v >= 0n ? v : shape(`${key} is not an unsigned integer`, o)
}

function intOrNull(o: Obj, key: string): bigint | null {
  return o[key] === null ? null : int(o, key)
}

function small(o: Obj, key: string): number {
  const v = int(o, key)
  return v <= 0xffffffffn ? Number(v) : shape(`${key} is not a u32`, o)
}

function str(o: Obj, key: string): string {
  const v = o[key]
  return typeof v === "string" ? v : shape(`${key} is not a string`, o)
}

function strOrNull(o: Obj, key: string): string | null {
  return o[key] === null ? null : str(o, key)
}

function bool(o: Obj, key: string): boolean {
  const v = o[key]
  return typeof v === "boolean" ? v : shape(`${key} is not a boolean`, o)
}

function side(o: Obj, key: string): Side {
  const v = o[key]
  return v === "bid" || v === "ask" ? v : shape(`${key} is not a side`, o)
}

function stamp(o: Obj): Stamp {
  return {
    height: int(o, "height"),
    stateRoot: strOrNull(o, "state_root"),
    certified: int(o, "certified"),
  }
}

/** `h.t.a`, the order ID's form in paths and pages. */
export function orderIdText(id: OrderId): string {
  return `${id.height}.${id.txIndex}.${id.actionIndex}`
}

export function parseOrderIdText(text: string): OrderId {
  const m = /^(\d+)\.(\d+)\.(\d+)$/.exec(text)
  if (!m) throw new NodeApiError(`not an order ID: ${text}`, 200)
  return { height: BigInt(m[1] as string), txIndex: Number(m[2]), actionIndex: Number(m[3]) }
}

function restingOrder(v: Json): RestingOrder {
  const o = obj(v, "order")
  return {
    order: parseOrderIdText(str(o, "order")),
    market: small(o, "market"),
    side: side(o, "side"),
    owner: str(o, "owner"),
    price: int(o, "price"),
    remaining: int(o, "remaining"),
  }
}

function trade(v: Json): Trade {
  const o = obj(v, "trade")
  return {
    cursor: str(o, "cursor"),
    market: small(o, "market"),
    taker: str(o, "taker"),
    takerSide: side(o, "taker_side"),
    maker: str(o, "maker"),
    makerOrder: parseOrderIdText(str(o, "maker_order")),
    price: int(o, "price"),
    size: int(o, "size"),
    takerFee: int(o, "taker_fee"),
    makerFee: int(o, "maker_fee"),
    time: intOrNull(o, "time"),
  }
}

function entry(o: Obj): ProvenEntry {
  return { key: str(o, "key"), element: strOrNull(o, "element"), proof: str(o, "proof") }
}

function certified(o: Obj): CertifiedAnswer {
  return {
    height: int(o, "height"),
    blockId: str(o, "block_id"),
    epoch: int(o, "epoch"),
    root: str(o, "root"),
    certificate: str(o, "certificate"),
  }
}

function level(v: Json): Level {
  const pair = arr(v, "level")
  const [price, lots] = pair
  return typeof price === "bigint" && typeof lots === "bigint" && pair.length === 2
    ? { price, lots }
    : shape("a level is not [price, lots]", v)
}

// ----- the client --------------------------------------------------------------

export interface NodeClientOptions {
  /** Where the API answers: the proxy (`/api/node`) or a node's address. */
  readonly baseUrl: string
  readonly fetch?: typeof fetch
}

export class NodeClient {
  private readonly base: string
  private readonly fetcher: typeof fetch

  constructor(options: NodeClientOptions) {
    this.base = options.baseUrl.replace(/\/+$/, "")
    this.fetcher = options.fetch ?? globalThis.fetch.bind(globalThis)
  }

  private async call(path: string, init?: RequestInit, absent?: number): Promise<Obj | undefined> {
    const response = await this.fetcher(`${this.base}${path}`, {
      ...init,
      headers: { accept: "application/json", ...(init?.headers ?? {}) },
    })
    const text = await response.text()
    let body: Json
    try {
      body = parseJson(text)
    } catch {
      throw new NodeApiError(`${response.status} with a body that is not JSON`, response.status)
    }
    if (response.status === absent) return undefined
    if (!response.ok) {
      const error =
        typeof body === "object" &&
        body !== null &&
        !Array.isArray(body) &&
        typeof body.error === "string"
          ? body.error
          : `HTTP ${response.status}`
      throw new NodeApiError(error, response.status, body)
    }
    return obj(body, "the answer")
  }

  private async get(path: string): Promise<Obj> {
    return (await this.call(path)) as Obj
  }

  async status(): Promise<NodeStatus> {
    const o = await this.get("/status")
    return {
      started: bool(o, "started"),
      view: int(o, "view"),
      committed: int(o, "committed"),
      applied: int(o, "applied"),
      certified: int(o, "certified"),
      epoch: int(o, "epoch"),
      halted: bool(o, "halted"),
      follower: bool(o, "follower"),
      peersConnected: small(o, "peers_connected"),
      nextLeader: strOrNull(o, "next_leader"),
    }
  }

  async markets(): Promise<MarketsView> {
    const o = await this.get("/markets")
    return {
      ...stamp(o),
      assets: arr(o.assets, "assets").map((v) => {
        const a = obj(v, "asset")
        return { id: small(a, "id"), symbol: str(a, "symbol"), decimals: small(a, "decimals") }
      }),
      markets: arr(o.markets, "markets").map((v) => {
        const m = obj(v, "market")
        return {
          id: small(m, "id"),
          base: small(m, "base"),
          quote: small(m, "quote"),
          lotSize: int(m, "lot_size"),
          tickValue: int(m, "tick_value"),
          minLots: int(m, "min_lots"),
          makerFeeBps: small(m, "maker_fee_bps"),
          takerFeeBps: small(m, "taker_fee_bps"),
        }
      }),
    }
  }

  async book(market: number, depth?: number): Promise<BookView> {
    const query = depth === undefined ? "" : `?depth=${depth}`
    const o = await this.get(`/book/${market}${query}`)
    return {
      ...stamp(o),
      market: small(o, "market"),
      bids: arr(o.bids, "bids").map(level),
      asks: arr(o.asks, "asks").map(level),
    }
  }

  /** Fills after `after` (a cursor), or the newest when it is absent (D-134). */
  async trades(market: number, page: { after?: string; limit?: number } = {}): Promise<TradesPage> {
    const o = await this.get(`/trades/${market}${query(page)}`)
    return {
      ...stamp(o),
      trades: arr(o.trades, "trades").map(trade),
      next: strOrNull(o, "next"),
      truncated: bool(o, "truncated"),
    }
  }

  async account(account: Uint8Array | string): Promise<AccountView> {
    const o = await this.get(`/account/${hexOf(account)}`)
    return {
      ...stamp(o),
      account: str(o, "account"),
      nonce: int(o, "nonce"),
      openOrders: small(o, "open_orders"),
      balances: arr(o.balances, "balances").map((v) => {
        const b = obj(v, "balance")
        return {
          asset: small(b, "asset"),
          available: int(b, "available"),
          locked: int(b, "locked"),
        }
      }),
      agents: (o.agents === undefined ? [] : arr(o.agents, "agents")).map((v) => {
        const a = obj(v, "agent")
        return {
          key: str(a, "key"),
          name: str(a, "name"),
          approval: int(a, "approval"),
          expiresAt: int(a, "expires_at"),
          nonce: int(a, "nonce"),
        }
      }),
    }
  }

  /** D-214: an agent's record for an account, proven present or absent. */
  async agentProof(account: Uint8Array | string, agent: Uint8Array | string): Promise<AgentProof> {
    const o = await this.get(`/proof/agent/${hexOf(account)}/${hexOf(agent)}`)
    const record = o.record === null ? null : obj(o.record ?? null, "record")
    return {
      ...certified(o),
      ...entry(o),
      account: str(o, "account"),
      agent: str(o, "agent"),
      record:
        record === null
          ? null
          : {
              approval: int(record, "approval"),
              expiresAt: int(record, "expires_at"),
              nonce: int(record, "nonce"),
              name: str(record, "name"),
            },
    }
  }

  /** D-222: a validator's stake, from the executed state. */
  async validator(validator: Uint8Array | string): Promise<ValidatorView> {
    const o = await this.get(`/validator/${hexOf(validator)}`)
    const caught = o.caught === null ? null : obj(o.caught ?? null, "caught")
    return {
      validator: str(o, "validator"),
      operator: strOrNull(o, "operator"),
      bonded: int(o, "bonded"),
      unbonding: arr(o.unbonding, "unbonding").map((v) => {
        const u = obj(v, "unbonding funds")
        return { requestedAt: int(u, "requested_at"), amount: int(u, "amount"), releasesAt: int(u, "releases_at") }
      }),
      servedUntil: int(o, "served_until"),
      member: bool(o, "member"),
      pending: bool(o, "pending"),
      caught:
        caught === null
          ? null
          : {
              epoch: int(caught, "epoch"),
              power: int(caught, "power"),
              total: int(caught, "total"),
              offenceTime: int(caught, "offence_time"),
              base: int(caught, "base"),
              ratePpb: small(caught, "rate_ppb"),
              slashed: int(caught, "slashed"),
              frozenUntil: intOrNull(caught, "frozen_until"),
            },
      bondAsset: small(o, "bond_asset"),
      minBond: int(o, "min_bond"),
      time: int(o, "time"),
    }
  }

  /** D-222: a validator's stake elements, proven or proven absent, with the unbonding funds asked at `unbonding`. */
  async validatorProof(validator: Uint8Array | string, unbonding: readonly bigint[] = []): Promise<ValidatorProof> {
    const query = unbonding.length === 0 ? "" : `?unbonding=${unbonding.join(",")}`
    const o = await this.get(`/proof/validator/${hexOf(validator)}${query}`)
    const part = (key: string) => obj(o[key] ?? null, key)
    const registration = part("registration")
    const bond = part("bond")
    const served = part("served")
    return {
      ...certified(o),
      validator: str(o, "validator"),
      registration: { ...entry(registration), operator: strOrNull(registration, "operator") },
      bond: { ...entry(bond), bonded: int(bond, "bonded") },
      caught: entry(part("caught")),
      served: { ...entry(served), servedUntil: int(served, "served_until") },
      unbonding: arr(o.unbonding, "unbonding").map((v) => {
        const u = obj(v, "unbonding funds")
        return { ...entry(u), requestedAt: int(u, "requested_at"), amount: int(u, "amount") }
      }),
    }
  }

  /** Resting orders, oldest first, after `after`. */
  async accountOrders(
    account: Uint8Array | string,
    page: { after?: OrderId; limit?: number } = {}
  ): Promise<OrdersPage> {
    const after = page.after === undefined ? undefined : orderIdText(page.after)
    const o = await this.get(
      `/account/${hexOf(account)}/orders${query({ after, limit: page.limit })}`
    )
    const next = strOrNull(o, "next")
    return {
      ...stamp(o),
      orders: arr(o.orders, "orders").map(restingOrder),
      next: next === null ? null : parseOrderIdText(next),
    }
  }

  /** The account's newest fills (D-133). */
  async accountTrades(
    account: Uint8Array | string,
    page: { limit?: number } = {}
  ): Promise<TradesPage> {
    const o = await this.get(`/account/${hexOf(account)}/trades${query(page)}`)
    return {
      ...stamp(o),
      trades: arr(o.trades, "trades").map(trade),
      next: strOrNull(o, "next"),
      truncated: bool(o, "truncated"),
    }
  }

  /** The order if it rests, else `undefined`. */
  async order(id: OrderId): Promise<RestingOrder | undefined> {
    const o = await this.call(`/order/${id.height}/${id.txIndex}/${id.actionIndex}`, undefined, 404)
    return o === undefined ? undefined : restingOrder(o)
  }

  /** D-205: an account's nonce and balances, proven at a certified height. */
  async accountProof(account: Uint8Array | string): Promise<AccountProof> {
    const o = await this.get(`/proof/account/${hexOf(account)}`)
    const nonce = obj(o.nonce ?? null, "nonce")
    return {
      ...certified(o),
      account: str(o, "account"),
      nonce: { ...entry(nonce), value: int(nonce, "value") },
      balances: arr(o.balances, "balances").map((v) => {
        const b = obj(v, "balance")
        return {
          ...entry(b),
          asset: small(b, "asset"),
          available: int(b, "available"),
          locked: int(b, "locked"),
        }
      }),
    }
  }

  /** D-205: an order by its market and ID, proven present or absent. */
  async orderProof(market: number, id: OrderId): Promise<OrderProof> {
    const o = await this.get(`/proof/order/${market}/${orderIdText(id)}`)
    const resting = o.resting === null ? null : obj(o.resting ?? null, "resting")
    return {
      ...certified(o),
      ...entry(o),
      market: small(o, "market"),
      order: parseOrderIdText(str(o, "order")),
      resting:
        resting === null
          ? null
          : {
              owner: str(resting, "owner"),
              side: side(resting, "side"),
              price: int(resting, "price"),
              remaining: int(resting, "remaining"),
            },
    }
  }

  /** D-205: epoch links from epoch `from`, a page at a time. */
  async epochs(from: bigint): Promise<EpochsPage> {
    const o = await this.get(`/epochs${query({ from: from.toString() })}`)
    return {
      from: int(o, "from"),
      epoch: int(o, "epoch"),
      links: arr(o.links, "links").map((v) => {
        const l = obj(v, "link")
        return { epoch: int(l, "epoch"), link: str(l, "link") }
      }),
      next: intOrNull(o, "next"),
    }
  }

  async transaction(id: Uint8Array | string): Promise<TxStatus> {
    const o = await this.call(`/tx/${hexOf(id)}`, undefined, 404)
    if (o === undefined) return { status: "unknown" }
    const status = str(o, "status")
    if (status === "pending" || status === "in_flight") return { status }
    if (status !== "committed") shape(`status ${status}`, o)
    const receipt = obj(o.receipt ?? null, "receipt")
    return {
      status,
      height: int(o, "height"),
      time: intOrNull(o, "time"),
      receipt: decodeReceipt(fromHex(str(receipt, "bytes"))),
    }
  }

  /**
   * D-214: a payload entry, kind byte first (a wallet action or an agent
   * transaction, D-212), answered as [`NodeClient.submit`] is.
   */
  async submitEntry(entry: Uint8Array): Promise<Submitted> {
    const o = (await this.call("/entry", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ entry: toHex(entry) }),
    })) as Obj
    const status = str(o, "status")
    if (status !== "admitted" && status !== "known") shape(`status ${status}`, o)
    return { id: str(o, "id"), status }
  }

  async submit(tx: Transaction): Promise<Submitted> {
    const o = (await this.call("/tx", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ tx: toHex(encodeTransaction(tx)) }),
    })) as Obj
    const status = str(o, "status")
    if (status !== "admitted" && status !== "known") shape(`status ${status}`, o)
    return { id: str(o, "id"), status }
  }
}

function hexOf(id: Uint8Array | string): string {
  const text = typeof id === "string" ? id : toHex(id)
  if (!/^[0-9a-f]{64}$/.test(text)) throw new RangeError("expected 32 bytes")
  return text
}

function query(params: Record<string, string | number | undefined>): string {
  const parts = Object.entries(params)
    .filter((e): e is [string, string | number] => e[1] !== undefined)
    .map(([k, v]) => `${k}=${encodeURIComponent(String(v))}`)
  return parts.length === 0 ? "" : `?${parts.join("&")}`
}
