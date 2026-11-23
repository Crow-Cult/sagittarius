/**
 * Trading on a devnet, for working on the screens (W1.4): splits the funded
 * client's balances with a second account, then both place orders around a
 * drifting mid price, so the book fills and trades print.
 *
 *     python3 scripts/devnet.py --keep --dir /tmp/devnet        # from the repo root
 *     cd web/app && bun scripts/devnet-activity.ts --node 127.0.0.1:PORT --dir /tmp/devnet
 *
 * Options: `--rate N` transactions a second (default 4), `--seconds N` (default:
 * until Ctrl-C). Talks to the node directly, not through the app's proxy.
 */
import { readFileSync } from "node:fs"
import { join } from "node:path"

import {
  type Action,
  NodeApiError,
  NodeClient,
  accountId,
  contextOfGenesis,
  encodeBody,
  fromHex,
  generateSecretKey,
  publicKeyOf,
  signTransaction,
} from "@sagittarius/sdk"

function arg(name: string, fallback?: string): string | undefined {
  const i = process.argv.indexOf(`--${name}`)
  return i < 0 ? fallback : process.argv[i + 1]
}

const node = arg("node")
const dir = arg("dir")
if (!node || !dir) {
  console.error(
    "usage: bun scripts/devnet-activity.ts --node HOST:PORT --dir DEVNET_DIR [--rate N] [--seconds N]"
  )
  process.exit(2)
}
const rate = Number(arg("rate", "4"))
const seconds = arg("seconds") === undefined ? Infinity : Number(arg("seconds"))

const client = new NodeClient({ baseUrl: `http://${node}` })
const context = contextOfGenesis(
  fromHex(readFileSync(join(dir, "genesis.hex"), "utf8").trim())
)
const funded = fromHex(
  readFileSync(join(dir, "client", "consensus.key"), "utf8").trim()
)
const other = generateSecretKey()
const traders = [funded, other].map((secret) => ({
  secret,
  account: accountId(publicKeyOf(secret)),
  nonce: 0n,
}))

async function send(t: (typeof traders)[number], actions: Action[]) {
  const tx = signTransaction(context, t.secret, t.nonce, encodeBody(actions))
  try {
    await client.submit(tx)
    t.nonce++
  } catch (error) {
    // A stale or gapped nonce: read it again.
    if (error instanceof NodeApiError)
      t.nonce = (await client.account(t.account)).nonce
    else throw error
  }
}

async function committedNonce(t: (typeof traders)[number], target: bigint) {
  for (
    let i = 0;
    i < 200 && (await client.account(t.account)).nonce < target;
    i++
  )
    await Bun.sleep(100)
}

const { markets } = await client.markets()
const market = markets[0]
if (!market) throw new Error("no market")
const [a, b] = traders as [(typeof traders)[number], (typeof traders)[number]]
a.nonce = (await client.account(a.account)).nonce

// Half of every balance to the second trader.
const balances = (await client.account(a.account)).balances
await send(
  a,
  balances
    .filter((x) => x.available > 1n)
    .map((x) => ({
      kind: "transfer" as const,
      asset: x.asset,
      to: b.account,
      amount: x.available / 2n,
    }))
)
await committedNonce(a, a.nonce)
console.log(
  `funded ${Buffer.from(b.account).toString("hex").slice(0, 12)}…; trading on market ${market.id}`
)

let mid = 6_500_000n
const started = Date.now()
for (let n = 0; (Date.now() - started) / 1000 < seconds; n++) {
  mid += BigInt(Math.round((Math.random() - 0.5) * 40))
  const t = n % 2 === 0 ? a : b
  const side = Math.random() < 0.5 ? "bid" : "ask"
  // Mostly resting orders a few ticks from the mid; one in four crosses it.
  const cross = Math.random() < 0.25
  const offset = BigInt(1 + Math.floor(Math.random() * 30))
  const price =
    side === "bid"
      ? cross
        ? mid + offset
        : mid - offset
      : cross
        ? mid - offset
        : mid + offset
  const size = BigInt(1 + Math.floor(Math.random() * 5))
  await send(t, [
    {
      kind: "place",
      market: market.id,
      side,
      price,
      size,
      tif: cross ? "ioc" : "gtc",
    },
  ])
  if (n % 50 === 49) console.log(`${n + 1} orders; mid ${mid}`)
  await Bun.sleep(1000 / rate)
}
