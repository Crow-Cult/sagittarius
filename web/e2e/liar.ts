/**
 * E8.6 (D-197, D-199): a node that lies, for the end-to-end suite only. It
 * stands between the app's server and one validator and forwards every
 * request; when a test asks it to, it lies in the node's live answers:
 * inflating an account's balance (`/account/{id}`) or the size of its first
 * listed order (`/account/{id}/orders`), or serving epoch links with a
 * signature byte changed (`/epochs`, E8.7). Proofs it forwards untouched: a
 * node cannot forge them, and the browser's light client must catch the
 * contradiction, or refuse the link.
 *
 *   bun liar.ts <port> <upstream URL>
 *   POST /__lie {"account": hex, "asset": n, "add": "decimal"}    a balance
 *   POST /__lie {"account": hex, "order": "decimal"}              an order
 *   POST /__lie {"account": hex}                                   stop
 *   POST /__lie {"epochs": true | false}                           links
 */
import { type IncomingMessage, createServer } from "node:http"

const [port, upstream] = [Number(process.argv[2]), process.argv[3] as string]
if (!port || !upstream) throw new Error("usage: bun liar.ts <port> <upstream>")

/** By account: the asset whose available balance is inflated, and by how much. */
const lies = new Map<string, { asset: number; add: bigint }>()
/** By account: lots added to the first listed order's remaining size. */
const orderLies = new Map<string, bigint>()
let forgeLinks = false

/** A link with one signature byte changed: still canonical, never valid. */
function forge(text: string): string {
  return text.replace(/("link":")([0-9a-f]+)"/, (_, head: string, hex: string) => {
    const at = Math.min(300, hex.length - 2)
    const byte = (parseInt(hex.slice(at, at + 2), 16) ^ 1).toString(16).padStart(2, "0")
    return `${head}${hex.slice(0, at)}${byte}${hex.slice(at + 2)}"`
  })
}

function inflateOrder(text: string, add: bigint): string {
  return text.replace(/("remaining":)(\d+)/, (_, head: string, n: string) => `${head}${BigInt(n) + add}`)
}

function inflate(text: string, lie: { asset: number; add: bigint }): string {
  // The node's JSON carries u64s as numbers; rewrite the digits, not a
  // float, so nothing else in the answer changes.
  const entry = new RegExp(`(\\{"asset":${lie.asset},"available":)(\\d+)`)
  return text.replace(entry, (_, head: string, n: string) => `${head}${BigInt(n) + lie.add}`)
}

async function answer(request: IncomingMessage, body: Buffer): Promise<Response> {
  const url = new URL(request.url ?? "/", "http://liar")
  if (url.pathname === "/__lie" && request.method === "POST") {
    const asked = JSON.parse(body.toString("utf8")) as {
      account?: string
      asset?: number
      add?: string
      order?: string
      epochs?: boolean
    }
    if (asked.epochs !== undefined) forgeLinks = asked.epochs
    if (asked.account !== undefined) {
      lies.delete(asked.account)
      orderLies.delete(asked.account)
      if (asked.asset !== undefined && asked.add !== undefined) {
        lies.set(asked.account, { asset: asked.asset, add: BigInt(asked.add) })
      }
      if (asked.order !== undefined) orderLies.set(asked.account, BigInt(asked.order))
    }
    return Response.json({ lies: lies.size + orderLies.size, forgeLinks })
  }
  let forwarded: Response
  try {
    forwarded = await fetch(`${upstream}${url.pathname}${url.search}`, {
      method: request.method,
      headers: request.headers["content-type"] ? { "content-type": request.headers["content-type"] } : {},
      body: request.method === "GET" || request.method === "HEAD" ? undefined : new Uint8Array(body),
    })
  } catch {
    // Transparent while the node is down (the restart test): what the
    // app's proxy says when it cannot reach a node itself.
    return Response.json({ error: "the node is unreachable" }, { status: 502 })
  }
  if (!forwarded.ok) return forwarded
  const rewrite = (text: string) =>
    new Response(text, { status: forwarded.status, headers: { "content-type": "application/json" } })
  if (url.pathname === "/epochs" && forgeLinks) return rewrite(forge(await forwarded.text()))
  const orders = /^\/account\/([0-9a-f]{64})\/orders$/.exec(url.pathname)?.[1]
  const orderLie = orders === undefined ? undefined : orderLies.get(orders)
  if (orderLie !== undefined) return rewrite(inflateOrder(await forwarded.text(), orderLie))
  const account = /^\/account\/([0-9a-f]{64})$/.exec(url.pathname)?.[1]
  const lie = account === undefined ? undefined : lies.get(account)
  if (!lie) return forwarded
  return rewrite(inflate(await forwarded.text(), lie))
}

createServer((request, response) => {
  const chunks: Buffer[] = []
  request.on("data", (c: Buffer) => chunks.push(c))
  request.on("end", async () => {
    const out = await answer(request, Buffer.concat(chunks))
    response.writeHead(out.status, {
      "content-type": out.headers.get("content-type") ?? "application/json",
    })
    response.end(Buffer.from(await out.arrayBuffer()))
  })
}).listen(port, "127.0.0.1")
console.log(`liar on ${port}, in front of ${upstream}`)
