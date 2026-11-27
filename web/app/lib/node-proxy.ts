/**
 * D-180: the app's server forwards an allowlist of a node's API to the
 * browser, so the node's API stays on localhost (D-88) and needs no CORS.
 *
 * Only the method and path patterns of `ROUTES` pass, with only their named
 * query parameters, each checked; the upstream URL is built from those
 * checked parts and the configured origin, never from the raw request, so a
 * request cannot point the proxy elsewhere. Request headers are not
 * forwarded. Limits: token buckets per client and in total, the request
 * body's and the answer's size, and how long the node may take. Counts live
 * in memory, per server instance, which suits the devnet; per-client limits
 * key on `X-Forwarded-For`, which a client can set unless a trusted proxy in
 * front of the app overwrites it.
 */

type Kind = "read" | "submit"

interface Route {
  readonly method: "GET" | "POST"
  readonly path: RegExp
  readonly query: Readonly<Record<string, RegExp>>
  readonly kind: Kind
}

const ID = "[0-9a-f]{64}"
const NUM = "(?:0|[1-9][0-9]{0,19})"
const LIMIT = /^(?:[1-9][0-9]{0,3})$/
const ORDER_ID = new RegExp(`^${NUM}\\.${NUM}\\.${NUM}$`)
const CURSOR = new RegExp(`^${NUM}\\.${NUM}\\.${NUM}\\.${NUM}$`)

/** What the browser may reach: the node's order-book reads, status,
 * blocks, certificates under either commitment, state proofs and epoch
 * links (D-205), transaction lookups and submission (D-180), agents'
 * proofs and wallet entries (D-214). */
export const ROUTES: readonly Route[] = [
  { method: "GET", path: /^status$/, query: {}, kind: "read" },
  { method: "GET", path: /^markets$/, query: {}, kind: "read" },
  {
    method: "GET",
    path: new RegExp(`^book/${NUM}$`),
    query: { depth: LIMIT },
    kind: "read",
  },
  {
    method: "GET",
    path: new RegExp(`^trades/${NUM}$`),
    query: { after: CURSOR, limit: LIMIT },
    kind: "read",
  },
  {
    method: "GET",
    path: new RegExp(`^account/${ID}$`),
    query: {},
    kind: "read",
  },
  {
    method: "GET",
    path: new RegExp(`^account/${ID}/orders$`),
    query: { after: ORDER_ID, limit: LIMIT },
    kind: "read",
  },
  {
    method: "GET",
    path: new RegExp(`^account/${ID}/trades$`),
    query: { limit: LIMIT },
    kind: "read",
  },
  {
    method: "GET",
    path: new RegExp(`^order/${NUM}/${NUM}/${NUM}$`),
    query: {},
    kind: "read",
  },
  {
    method: "GET",
    path: new RegExp(`^block/${NUM}$`),
    query: {},
    kind: "read",
  },
  {
    method: "GET",
    path: new RegExp(`^certificate/${NUM}$`),
    query: { commitment: /^[12]$/ },
    kind: "read",
  },
  // D-205: what a light client verifies. Each answer is bounded: an
  // account's proof by the asset count, links by the node's page of 16.
  {
    method: "GET",
    path: new RegExp(`^proof/account/${ID}$`),
    query: {},
    kind: "read",
  },
  {
    method: "GET",
    path: new RegExp(`^proof/order/${NUM}/${NUM}\\.${NUM}\\.${NUM}$`),
    query: {},
    kind: "read",
  },
  // D-214: an agent's record, or its absence (W4.7).
  {
    method: "GET",
    path: new RegExp(`^proof/agent/${ID}/${ID}$`),
    query: {},
    kind: "read",
  },
  {
    method: "GET",
    path: /^epochs$/,
    query: { from: new RegExp(`^${NUM}$`) },
    kind: "read",
  },
  { method: "GET", path: new RegExp(`^tx/${ID}$`), query: {}, kind: "read" },
  { method: "POST", path: /^tx$/, query: {}, kind: "submit" },
  // D-214: wallet actions and agent transactions, kind byte first (W4.7).
  { method: "POST", path: /^entry$/, query: {}, kind: "submit" },
]

export interface Bucket {
  /** Tokens added per second. */
  readonly rate: number
  /** Most tokens held: the burst. */
  readonly burst: number
}

export interface ProxyConfig {
  /** The node API's origin, e.g. `http://127.0.0.1:26700`. */
  readonly upstream: string
  readonly perClient: Readonly<Record<Kind, Bucket>>
  readonly total: Readonly<Record<Kind, Bucket>>
  readonly maxBodyBytes: number
  readonly maxResponseBytes: number
  readonly timeoutMs: number
  readonly fetch?: typeof fetch
  /** Milliseconds; for tests. */
  readonly now?: () => number
}

export const DEFAULTS: Omit<ProxyConfig, "upstream"> = {
  perClient: {
    read: { rate: 50, burst: 100 },
    submit: { rate: 20, burst: 40 },
  },
  total: {
    read: { rate: 500, burst: 1_000 },
    submit: { rate: 200, burst: 400 },
  },
  // A transaction is at most 64 KiB (D-17): 128 KiB of hex, plus JSON.
  maxBodyBytes: 256 * 1024,
  maxResponseBytes: 4 * 1024 * 1024,
  timeoutMs: 5_000,
}

/** Token buckets by key. Full buckets are forgotten, so memory stays bounded
 * by the clients active in the last `burst / rate` seconds. */
class Buckets {
  private readonly state = new Map<string, { tokens: number; at: number }>()

  constructor(private readonly bucket: Bucket) {}

  /** Takes a token; else the milliseconds until one is due. */
  take(key: string, now: number): number {
    const { rate, burst } = this.bucket
    const held = this.state.get(key)
    const tokens = held
      ? Math.min(burst, held.tokens + ((now - held.at) / 1000) * rate)
      : burst
    if (tokens < 1) {
      this.state.set(key, { tokens, at: now })
      return Math.ceil(((1 - tokens) / rate) * 1000)
    }
    this.state.set(key, { tokens: tokens - 1, at: now })
    if (this.state.size > 10_000) this.forgetFull(now)
    return 0
  }

  private forgetFull(now: number): void {
    const { rate, burst } = this.bucket
    for (const [key, held] of this.state) {
      if (held.tokens + ((now - held.at) / 1000) * rate >= burst)
        this.state.delete(key)
    }
  }
}

function json(
  status: number,
  body: unknown,
  headers: Record<string, string> = {}
): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: {
      "content-type": "application/json",
      "cache-control": "no-store",
      ...headers,
    },
  })
}

/** Reads at most `max` bytes of a stream; `undefined` if there are more. */
async function readCapped(
  body: ReadableStream<Uint8Array> | null,
  max: number
): Promise<Uint8Array<ArrayBuffer> | undefined> {
  if (body === null) return new Uint8Array()
  const reader = body.getReader()
  const parts: Uint8Array[] = []
  let size = 0
  for (;;) {
    const { done, value } = await reader.read()
    if (done) break
    size += value.length
    if (size > max) {
      await reader.cancel()
      return undefined
    }
    parts.push(value)
  }
  const out = new Uint8Array(size)
  let at = 0
  for (const part of parts) {
    out.set(part, at)
    at += part.length
  }
  return out
}

export function clientKey(request: Request): string {
  const forwarded = request.headers.get("x-forwarded-for")
  return forwarded?.split(",")[0]?.trim() || "unknown"
}

export interface NodeProxy {
  handle(request: Request, path: readonly string[]): Promise<Response>
}

export function createNodeProxy(config: ProxyConfig): NodeProxy {
  const origin = new URL(config.upstream).origin
  const now = config.now ?? (() => Date.now())
  const fetcher = config.fetch ?? globalThis.fetch.bind(globalThis)
  const perClient = {
    read: new Buckets(config.perClient.read),
    submit: new Buckets(config.perClient.submit),
  }
  const total = {
    read: new Buckets(config.total.read),
    submit: new Buckets(config.total.submit),
  }

  return {
    async handle(request, segments) {
      const path = segments.join("/")
      const matching = ROUTES.filter((r) => r.path.test(path))
      if (matching.length === 0)
        return json(404, { error: "not available through this app" })
      const route = matching.find((r) => r.method === request.method)
      if (route === undefined) {
        return json(
          405,
          { error: "method not allowed" },
          { allow: matching.map((r) => r.method).join(", ") }
        )
      }
      const incoming = new URL(request.url).searchParams
      const query = new URLSearchParams()
      for (const [name, value] of incoming) {
        const pattern = route.query[name]
        if (pattern === undefined || query.has(name) || !pattern.test(value)) {
          return json(400, {
            error: `query parameter ${name} is not accepted here`,
          })
        }
        query.set(name, value)
      }

      const at = now()
      const wait = Math.max(
        perClient[route.kind].take(clientKey(request), at),
        total[route.kind].take("*", at)
      )
      if (wait > 0) {
        return json(
          429,
          { error: "too many requests" },
          { "retry-after": String(Math.ceil(wait / 1000)) }
        )
      }

      let body: Uint8Array<ArrayBuffer> | undefined
      if (route.method === "POST") {
        if (
          !(request.headers.get("content-type") ?? "")
            .toLowerCase()
            .startsWith("application/json")
        ) {
          return json(415, { error: "expected application/json" })
        }
        body = await readCapped(request.body, config.maxBodyBytes)
        if (body === undefined) return json(413, { error: "request too large" })
      }

      const target = `${origin}/${path}${query.size > 0 ? `?${query}` : ""}`
      let upstream: Response
      try {
        upstream = await fetcher(target, {
          method: route.method,
          redirect: "error",
          headers:
            route.method === "POST"
              ? { "content-type": "application/json" }
              : {},
          ...(body === undefined ? {} : { body }),
          signal: AbortSignal.timeout(config.timeoutMs),
        })
      } catch (error) {
        const timedOut =
          error instanceof DOMException && error.name === "TimeoutError"
        return timedOut
          ? json(504, { error: "the node did not answer in time" })
          : json(502, { error: "the node is unreachable" })
      }
      let answer: Uint8Array<ArrayBuffer> | undefined
      try {
        answer = await readCapped(upstream.body, config.maxResponseBytes)
      } catch {
        return json(502, { error: "the node's answer was cut off" })
      }
      if (answer === undefined)
        return json(502, { error: "the node's answer is too large" })
      return new Response(answer, {
        status: upstream.status,
        headers: {
          "content-type":
            upstream.headers.get("content-type") ?? "application/json",
          "cache-control": "no-store",
        },
      })
    },
  }
}
