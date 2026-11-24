/**
 * D-181: the devnet faucet. The app's server holds the genesis faucet key
 * (never the browser) and mints fixed amounts of every asset to an account
 * that asks, within limits: once per account a day, a few times per address
 * an hour, and a cap per minute in total. Mints are sent one at a time with
 * the faucet's own nonce; a refusal re-reads the nonce and tries once more
 * (the devnet scripts use the same key).
 */
import {
  type Action,
  type Asset,
  NodeApiError,
  type NodeClient,
  type ProtocolContext,
  accountId,
  encodeBody,
  fromHex,
  publicKeyOf,
  signTransaction,
} from "@sagittarius/sdk"

import { clientKey } from "./node-proxy"

export interface FaucetLimits {
  /** Milliseconds between two mints to one account. */
  readonly perAccountMs: number
  /** Mints per client address per hour. */
  readonly perClientHour: number
  /** Mints per minute in total. */
  readonly totalMinute: number
}

export const FAUCET_LIMITS: FaucetLimits = {
  perAccountMs: 24 * 60 * 60 * 1000,
  perClientHour: 5,
  totalMinute: 30,
}

/** Whole units per asset symbol; others get 1,000. */
export const FAUCET_AMOUNTS: Readonly<Record<string, string>> = {
  BTC: "1",
  USDC: "100000",
}

export interface FaucetConfig {
  readonly node: NodeClient
  readonly context: ProtocolContext
  readonly secretKey: Uint8Array
  readonly limits: FaucetLimits
  readonly amounts?: Readonly<Record<string, string>>
  readonly now?: () => number
}

function json(
  status: number,
  body: unknown,
  headers: Record<string, string> = {}
): Response {
  return new Response(
    JSON.stringify(body, (_, v) => (typeof v === "bigint" ? v.toString() : v)),
    {
      status,
      headers: {
        "content-type": "application/json",
        "cache-control": "no-store",
        ...headers,
      },
    }
  )
}

/** Whole units of an asset as its smallest units. */
export function wholeUnits(text: string, asset: Asset): bigint {
  const m = /^(\d+)(?:\.(\d+))?$/.exec(text)
  if (!m || (m[2] ?? "").length > asset.decimals)
    throw new RangeError(`bad amount ${text}`)
  const fraction = (m[2] ?? "").padEnd(asset.decimals, "0")
  return BigInt((m[1] as string) + fraction)
}

export interface Faucet {
  handle(request: Request): Promise<Response>
}

export function createFaucet(config: FaucetConfig): Faucet {
  const now = config.now ?? (() => Date.now())
  const amounts = config.amounts ?? FAUCET_AMOUNTS
  const lastByAccount = new Map<string, number>()
  const byClient = new Map<string, number[]>()
  let recent: number[] = []
  let nonce: bigint | undefined
  // One mint at a time, in arrival order.
  let chain: Promise<unknown> = Promise.resolve()
  const faucet = accountId(publicKeyOf(config.secretKey))

  async function mint(
    to: Uint8Array
  ): Promise<{ id: string; actions: Action[] }> {
    const { assets } = await config.node.markets()
    const actions: Action[] = assets.map((a) => ({
      kind: "mint",
      asset: a.id,
      to,
      amount: wholeUnits(amounts[a.symbol] ?? "1000", a),
    }))
    const body = encodeBody(actions)
    for (let attempt = 0; ; attempt++) {
      if (nonce === undefined) nonce = (await config.node.account(faucet)).nonce
      const tx = signTransaction(config.context, config.secretKey, nonce, body)
      try {
        const { id } = await config.node.submit(tx)
        nonce += 1n
        return { id, actions }
      } catch (error) {
        nonce = undefined
        if (!(error instanceof NodeApiError) || attempt > 0) throw error
      }
    }
  }

  return {
    async handle(request) {
      let account: string
      try {
        const body = (await request.json()) as { account?: unknown }
        if (
          typeof body.account !== "string" ||
          !/^[0-9a-f]{64}$/.test(body.account)
        )
          throw new Error()
        account = body.account
      } catch {
        return json(400, { error: 'expected {"account": "<64 hex digits>"}' })
      }
      const at = now()
      const last = lastByAccount.get(account)
      if (last !== undefined && at - last < config.limits.perAccountMs) {
        const wait = Math.ceil(
          (config.limits.perAccountMs - (at - last)) / 1000
        )
        return json(
          429,
          { error: "this account was funded recently" },
          { "retry-after": String(wait) }
        )
      }
      const client = clientKey(request)
      const hour = (byClient.get(client) ?? []).filter(
        (t) => at - t < 3_600_000
      )
      recent = recent.filter((t) => at - t < 60_000)
      if (
        hour.length >= config.limits.perClientHour ||
        recent.length >= config.limits.totalMinute
      ) {
        return json(
          429,
          { error: "the faucet is busy; try again later" },
          { "retry-after": "60" }
        )
      }
      lastByAccount.set(account, at)
      byClient.set(client, [...hour, at])
      recent.push(at)
      const result = chain.then(() => mint(fromHex(account)))
      chain = result.catch(() => undefined)
      try {
        const { id, actions } = await result
        return json(200, {
          id,
          minted: actions.map((a) =>
            a.kind === "mint" ? { asset: a.asset, amount: a.amount } : null
          ),
        })
      } catch (error) {
        // Nothing was minted: let the account ask again.
        lastByAccount.delete(account)
        const message = error instanceof Error ? error.message : "unknown error"
        return json(502, { error: `the faucet could not mint: ${message}` })
      }
    },
  }
}
