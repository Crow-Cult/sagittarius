/**
 * E8.5 (D-198): the light client against running nodes, as the browser runs
 * it. From the genesis file alone it follows `/epochs` to the node's epoch,
 * then checks an account's proof and the proof of each order the node lists
 * for it, on every node given. scripts/devnet.py runs this on version 3,
 * after a change of membership, with `--light-client`.
 *
 *   bun scripts/light-check.ts --genesis FILE --account HEX --nonce N
 *       --min-epoch E http://host:port [http://host:port ...]
 *
 * Waits (up to 60 s) for a certified answer whose proven nonce is N, so that
 * every order the account placed lies at or below the proven height. Prints
 * one JSON line per node; exits 1 on any refusal.
 */
import { readFileSync } from "node:fs"

import { LightClient, NodeClient, NodeApiError, Refused, fromHex, toHex } from "../src/index.ts"

function argument(name: string): string {
  const at = process.argv.indexOf(`--${name}`)
  const value = at < 0 ? undefined : process.argv[at + 1]
  if (value === undefined) throw new Error(`--${name} is required`)
  return value
}

const genesis = fromHex(readFileSync(argument("genesis"), "utf8").trim())
const account = argument("account")
const accountBytes = fromHex(account)
const nonce = BigInt(argument("nonce"))
const minEpoch = BigInt(argument("min-epoch"))
const apis = process.argv.slice(2).filter((a) => a.startsWith("http"))
if (apis.length === 0) throw new Error("no node APIs given")

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms))

async function check(api: string): Promise<Record<string, unknown>> {
  const node = new NodeClient({ baseUrl: api })
  const client = await LightClient.open(genesis)
  const epoch = await client.sync((from) => node.epochs(from))
  if (epoch < minEpoch) throw new Error(`${api}: epoch ${epoch}, expected at least ${minEpoch}`)
  const changed = client.setOf(epoch)!.entries.map((e) => toHex(e.id)).join() !==
    client.setOf(0n)!.entries.map((e) => toHex(e.id)).join()

  // A node answers 503 until it holds a certified tree (D-205), e.g. just
  // after it restarts or joins; the browser waits, and so does this.
  const started = Date.now()
  const deadline = started + 60_000
  let unavailable = 0
  const proof = async () => {
    for (;;) {
      try {
        return await node.accountProof(account)
      } catch (e) {
        if (!(e instanceof NodeApiError) || e.status !== 503 || Date.now() > deadline) throw e
        unavailable++
        await sleep(500)
      }
    }
  }
  let answer = await proof()
  let verified = client.verifyAccount(answer, accountBytes)
  while (verified.nonce !== nonce) {
    if (verified.nonce > nonce || Date.now() > deadline) {
      throw new Error(`${api}: proven nonce ${verified.nonce} at ${verified.height}, expected ${nonce}`)
    }
    await sleep(500)
    // A proof certified in an epoch the client has not followed yet: sync.
    await client.sync((from) => node.epochs(from))
    answer = await proof()
    verified = client.verifyAccount(answer, accountBytes)
  }

  // The same answer, one value changed, is refused.
  try {
    client.verifyAccount({ ...answer, nonce: { ...answer.nonce, value: nonce + 1n } }, accountBytes)
    throw new Error(`${api}: a changed nonce verified`)
  } catch (e) {
    if (!(e instanceof Refused)) throw e
  }

  // The node's list of the account's orders is not proven (D-197); each
  // order in it is, by ID, and must rest at or below the proven height.
  const listed = (await node.accountOrders(account, { limit: 100 })).orders
  let proven = 0
  for (const order of listed) {
    if (order.order.height > verified.height) continue
    const o = client.verifyOrder(await node.orderProof(order.market, order.order), order.market, order.order)
    if (o.resting === null || toHex(o.resting.owner) !== account || o.resting.price !== order.price) {
      throw new Error(`${api}: order ${JSON.stringify(order.order, (_, v) => (typeof v === "bigint" ? `${v}` : v))} is not as listed`)
    }
    proven++
  }
  if (proven === 0) throw new Error(`${api}: no order to prove`)
  return {
    api,
    epoch: `${epoch}`,
    set_changed: changed,
    proof_height: `${verified.height}`,
    proof_epoch: `${verified.epoch}`,
    nonce: `${verified.nonce}`,
    balances: verified.balances.map((b) => ({ asset: b.asset, available: `${b.available}`, locked: `${b.locked}` })),
    orders_proven: proven,
    unavailable,
    waited_ms: Date.now() - started,
  }
}

let failed = false
for (const api of apis) {
  try {
    console.log(JSON.stringify(await check(api)))
  } catch (e) {
    failed = true
    console.log(JSON.stringify({ api, error: e instanceof Error ? e.message : String(e) }))
  }
}
process.exit(failed ? 1 : 0)
