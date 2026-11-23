/**
 * W1.3 smoke test against a running devnet, through the D-180 proxy:
 *
 *     python3 scripts/devnet.py --keep --dir /tmp/devnet        # from the repo root
 *     cd web/app && bun scripts/devnet-smoke.ts --node 127.0.0.1:PORT --dir /tmp/devnet
 *
 * `--node` is one validator's API (devnet.py prints them); `--dir` holds the
 * devnet's `genesis.hex` and its funded client key (`client/consensus.key`).
 * By default the proxy runs in this process; with `--app http://localhost:3000`
 * the requests go through a running app instead (`bun run dev` with
 * `SAGITTARIUS_NODE_API=http://127.0.0.1:PORT`).
 *
 * It reads the status, markets, the book and the client's account; signs and
 * submits a resting ask; waits for its receipt; finds the order resting;
 * cancels it; and checks that a path outside the allowlist is refused.
 */
import { readFileSync } from "node:fs"
import { join } from "node:path"

import {
  type Action,
  NodeClient,
  accountId,
  contextOfGenesis,
  encodeBody,
  fromHex,
  publicKeyOf,
  signTransaction,
  toHex,
} from "@sagittarius/sdk"

import { DEFAULTS, createNodeProxy } from "../lib/node-proxy"

function arg(name: string): string | undefined {
  const i = process.argv.indexOf(`--${name}`)
  return i < 0 ? undefined : process.argv[i + 1]
}

const node = arg("node")
const dir = arg("dir")
if (!node || !dir) {
  console.error(
    "usage: bun scripts/devnet-smoke.ts --node HOST:PORT --dir DEVNET_DIR [--app URL]"
  )
  process.exit(2)
}

let base = arg("app")
let server: ReturnType<typeof Bun.serve> | undefined
if (base === undefined) {
  const proxy = createNodeProxy({ ...DEFAULTS, upstream: `http://${node}` })
  server = Bun.serve({
    port: 0,
    fetch: (request) =>
      proxy.handle(
        request,
        new URL(request.url).pathname.replace(/^\/api\/node\//, "").split("/")
      ),
  })
  base = `http://127.0.0.1:${server.port}`
}
const api = `${base.replace(/\/+$/, "")}/api/node`
const client = new NodeClient({ baseUrl: api })

const context = contextOfGenesis(
  fromHex(readFileSync(join(dir, "genesis.hex"), "utf8").trim())
)
const secret = fromHex(
  readFileSync(join(dir, "client", "consensus.key"), "utf8").trim()
)
const me = accountId(publicKeyOf(secret))

function step(what: string, detail = ""): void {
  console.log(`ok  ${what}${detail ? `: ${detail}` : ""}`)
}

async function committed(id: string) {
  for (let i = 0; i < 200; i++) {
    const tx = await client.transaction(id)
    if (tx.status === "committed") return tx
    await Bun.sleep(100)
  }
  throw new Error(`${id} not committed in 20 s`)
}

async function send(actions: Action[]) {
  const nonce = (await client.account(me)).nonce
  const tx = signTransaction(context, secret, nonce, encodeBody(actions))
  const submitted = await client.submit(tx)
  const done = await committed(submitted.id)
  if (done.receipt.kind !== "applied")
    throw new Error(`receipt ${done.receipt.kind}`)
  return done.receipt.results
}

try {
  const status = await client.status()
  if (!status.started || status.halted)
    throw new Error(`node not running: ${JSON.stringify(status)}`)
  step(
    "status",
    `committed ${status.committed}, epoch ${status.epoch}, version ${context.version}`
  )

  const { markets, assets } = await client.markets()
  const market = markets[0]
  if (!market) throw new Error("no market")
  step(
    "markets",
    `${assets.map((a) => a.symbol).join(", ")}; market ${market.id}`
  )

  const book = await client.book(market.id, 5)
  step(
    "book",
    `${book.bids.length} bid and ${book.asks.length} ask levels at height ${book.height}`
  )

  const account = await client.account(me)
  step(
    "account",
    `${toHex(me).slice(0, 12)}…, nonce ${account.nonce}, ${account.balances.length} balances`
  )

  // An ask far above the devnet's activity, so it rests.
  const price = 9_000_000n
  const [placed] = await send([
    {
      kind: "place",
      market: market.id,
      side: "ask",
      price,
      size: 1n,
      tif: "gtc",
    },
  ])
  if (placed?.kind !== "placed" || placed.rested !== 1n)
    throw new Error(
      `placed: ${JSON.stringify(placed, (_, v) => (typeof v === "bigint" ? `${v}` : v))}`
    )
  step(
    "signed, submitted and committed a resting ask",
    `order ${placed.order.height}.${placed.order.txIndex}.${placed.order.actionIndex}`
  )

  const resting = await client.order(placed.order)
  if (resting?.price !== price || resting.owner !== toHex(me))
    throw new Error("the order does not rest")
  step("the order rests", `${resting.remaining} lot at ${resting.price}`)

  const [cancelled] = await send([
    { kind: "cancel", market: market.id, order: placed.order },
  ])
  if (cancelled?.kind !== "done") throw new Error(`cancel: ${cancelled?.kind}`)
  if ((await client.order(placed.order)) !== undefined)
    throw new Error("still resting after cancel")
  step("cancelled it")

  const refused = await fetch(`${api}/metrics`)
  if (refused.status !== 404)
    throw new Error(`/metrics answered ${refused.status}`)
  step("paths outside the allowlist are refused", "/metrics 404")
  console.log("smoke test passed")
} catch (error) {
  console.error(`FAILED: ${error instanceof Error ? error.message : error}`)
  process.exitCode = 1
} finally {
  server?.stop(true)
}
