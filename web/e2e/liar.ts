/**
 * E8.6 (D-197, D-199): a node that lies, for the end-to-end suite only. It
 * stands between the app's server and one validator and forwards every
 * request; when a test asks it to, it inflates an account's balance in that
 * account's live `/account/{id}` answers. Proofs it forwards untouched: a
 * node cannot forge them, and the browser's light client must catch the
 * contradiction.
 *
 *   bun liar.ts <port> <upstream URL>
 *   POST /__lie {"account": hex, "asset": n, "add": "decimal"}   lie
 *   POST /__lie {"account": hex}                                  stop
 */
import { type IncomingMessage, createServer } from "node:http"

const [port, upstream] = [Number(process.argv[2]), process.argv[3] as string]
if (!port || !upstream) throw new Error("usage: bun liar.ts <port> <upstream>")

/** By account: the asset whose available balance is inflated, and by how much. */
const lies = new Map<string, { asset: number; add: bigint }>()

function inflate(text: string, lie: { asset: number; add: bigint }): string {
  // The node's JSON carries u64s as numbers; rewrite the digits, not a
  // float, so nothing else in the answer changes.
  const entry = new RegExp(`(\\{"asset":${lie.asset},"available":)(\\d+)`)
  return text.replace(entry, (_, head: string, n: string) => `${head}${BigInt(n) + lie.add}`)
}

async function answer(request: IncomingMessage, body: Buffer): Promise<Response> {
  const url = new URL(request.url ?? "/", "http://liar")
  if (url.pathname === "/__lie" && request.method === "POST") {
    const asked = JSON.parse(body.toString("utf8")) as { account: string; asset?: number; add?: string }
    if (asked.asset === undefined || asked.add === undefined) lies.delete(asked.account)
    else lies.set(asked.account, { asset: asked.asset, add: BigInt(asked.add) })
    return Response.json({ lies: lies.size })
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
  const account = /^\/account\/([0-9a-f]{64})$/.exec(url.pathname)?.[1]
  const lie = account === undefined ? undefined : lies.get(account)
  if (!lie || !forwarded.ok) return forwarded
  return new Response(inflate(await forwarded.text(), lie), {
    status: forwarded.status,
    headers: { "content-type": "application/json" },
  })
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
