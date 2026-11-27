/**
 * D-180: the proxy forwards exactly its allowlist, builds the upstream URL
 * from checked parts only, and enforces its limits. Against a real local
 * server standing in for the node.
 */
import { afterAll, describe, expect, test } from "bun:test"

import {
  DEFAULTS,
  ROUTES,
  type ProxyConfig,
  clientKey,
  createNodeProxy,
} from "./node-proxy"

type Seen = {
  method: string
  url: string
  body: string
  headers: Record<string, string>
}
const seen: Seen[] = []
const node = Bun.serve({
  port: 0,
  async fetch(request) {
    const url = new URL(request.url)
    seen.push({
      method: request.method,
      url: url.pathname + url.search,
      body: await request.text(),
      headers: Object.fromEntries(request.headers),
    })
    if (url.pathname === "/slow") return new Promise(() => {})
    if (url.pathname === "/status")
      return Response.json({ started: true, view: 1 })
    if (url.pathname.startsWith("/book/7"))
      return Response.json({ error: "unknown market" }, { status: 404 })
    if (url.pathname.startsWith("/certificate/"))
      return new Response("x".repeat(2_000))
    if (url.pathname.startsWith("/block/9")) return new Promise(() => {})
    return Response.json({ path: url.pathname, query: url.search })
  },
})
afterAll(() => node.stop(true))

const A = "0a".repeat(32)
let clock = 0
function proxy(overrides: Partial<ProxyConfig> = {}) {
  return createNodeProxy({
    ...DEFAULTS,
    upstream: `http://127.0.0.1:${node.port}`,
    now: () => clock,
    ...overrides,
  })
}
function request(
  path: string,
  init: RequestInit & { ip?: string } = {}
): [Request, string[]] {
  const url = new URL(`http://app.test/api/node/${path}`)
  const headers = new Headers(init.headers)
  if (init.ip) headers.set("x-forwarded-for", init.ip)
  const segments = url.pathname.replace("/api/node/", "").split("/")
  return [new Request(url, { ...init, headers }), segments]
}

describe("the allowlist", () => {
  const p = proxy()

  test("every D-180 read and the submission pass, with their checked query", async () => {
    const reads = [
      "status",
      "markets",
      "book/0?depth=5",
      "trades/0?after=1.2.0.1&limit=100",
      `account/${A}`,
      `account/${A}/orders?after=1.0.1&limit=10`,
      `account/${A}/trades?limit=10`,
      "order/1/2/0",
      "block/3",
      "certificate/10?commitment=2",
      `proof/account/${A}`,
      "proof/order/0/1.2.0",
      `proof/agent/${A}/${A}`,
      "epochs?from=3",
      "epochs",
      `tx/${A}`,
    ]
    for (const path of reads) {
      const response = await p.handle(...request(path))
      expect({ path, status: response.status }).toEqual({ path, status: 200 })
      expect(seen.at(-1)?.url).toBe(`/${path}`)
    }
    const submitted = await p.handle(
      ...request("tx", {
        method: "POST",
        body: '{"tx":"00"}',
        headers: { "content-type": "application/json" },
      })
    )
    expect(submitted.status).toBe(200)
    expect(seen.at(-1)).toMatchObject({
      method: "POST",
      url: "/tx",
      body: '{"tx":"00"}',
    })
    const entry = await p.handle(
      ...request("entry", {
        method: "POST",
        body: '{"entry":"0300"}',
        headers: { "content-type": "application/json" },
      })
    )
    expect(entry.status).toBe(200)
    expect(seen.at(-1)).toMatchObject({
      method: "POST",
      url: "/entry",
      body: '{"entry":"0300"}',
    })
  })

  test("the node's answer passes through, status and body", async () => {
    const response = await p.handle(...request("book/7"))
    expect(response.status).toBe(404)
    expect(await response.json()).toEqual({ error: "unknown market" })
    expect(response.headers.get("cache-control")).toBe("no-store")
  })

  test("anything else is refused without reaching the node", async () => {
    const before = seen.length
    for (const path of [
      "txs",
      "set-change",
      "validators",
      "samples",
      "samples/drain",
      "metrics",
      "status/extra",
      "account/XYZ",
      `account/${A.toUpperCase()}`,
      "book/01",
      "book/-1",
      "..%2Fmetrics",
      "",
      "proof/account/XYZ",
      "proof/order/0/1.2",
      "proof/order/0/1/2/0",
      "proof/order/x/1.2.0",
      "proof",
      `proof/agent/${A}`,
      `proof/agent/${A}/XYZ`,
      `proof/agent/${A}/${A}/0`,
      "entries",
      "epochs/0",
    ]) {
      const response = await p.handle(...request(path))
      expect({ path, status: response.status }).toEqual({ path, status: 404 })
    }
    expect(
      (await p.handle(...request("status", { method: "POST", body: "{}" })))
        .status
    ).toBe(405)
    expect((await p.handle(...request("tx", { method: "GET" }))).status).toBe(
      405
    )
    for (const path of [
      "book/0?depth=0",
      "book/0?depth=abc",
      "book/0?depth=5&depth=6",
      "book/0?other=1",
      "trades/0?after=1.2.3",
      "status?x=1",
      "certificate/10?commitment=3",
      "certificate/10?commitment=02",
      "epochs?from=-1",
      "epochs?from=01",
      "epochs?limit=5",
      `proof/account/${A}?at=10`,
    ]) {
      expect({
        path,
        status: (await p.handle(...request(path))).status,
      }).toEqual({ path, status: 400 })
    }
    expect(seen.length).toBe(before)
  })

  test("request headers are not forwarded", async () => {
    await p.handle(
      ...request("status", {
        headers: { cookie: "session=1", authorization: "Bearer x" },
      })
    )
    const headers = seen.at(-1)?.headers ?? {}
    expect(headers.cookie).toBeUndefined()
    expect(headers.authorization).toBeUndefined()
  })

  test("the table has two submission routes, and every pattern is anchored", () => {
    // Transactions (D-180), and wallet actions and agent transactions (D-214).
    expect(
      ROUTES.filter((r) => r.method === "POST").map((r) => r.path.source)
    ).toEqual(["^tx$", "^entry$"])
    for (const r of ROUTES) {
      expect(r.path.source.startsWith("^") && r.path.source.endsWith("$")).toBe(
        true
      )
    }
  })
})

describe("the limits", () => {
  test("a client over its rate gets 429 with Retry-After; others are not affected", async () => {
    clock = 1_000_000
    const p = proxy({
      perClient: { read: { rate: 1, burst: 2 }, submit: { rate: 1, burst: 1 } },
    })
    expect(
      (await p.handle(...request("status", { ip: "1.1.1.1" }))).status
    ).toBe(200)
    expect(
      (await p.handle(...request("status", { ip: "1.1.1.1" }))).status
    ).toBe(200)
    const third = await p.handle(...request("status", { ip: "1.1.1.1" }))
    expect(third.status).toBe(429)
    expect(third.headers.get("retry-after")).toBe("1")
    expect(
      (await p.handle(...request("status", { ip: "2.2.2.2" }))).status
    ).toBe(200)
    clock += 1_000
    expect(
      (await p.handle(...request("status", { ip: "1.1.1.1" }))).status
    ).toBe(200)
  })

  test("the total cap holds across clients", async () => {
    clock = 2_000_000
    const p = proxy({
      total: { read: { rate: 1, burst: 3 }, submit: { rate: 1, burst: 1 } },
    })
    const statuses = []
    for (const ip of ["a", "b", "c", "d"])
      statuses.push((await p.handle(...request("status", { ip }))).status)
    expect(statuses).toEqual([200, 200, 200, 429])
  })

  test("reads and submissions are counted apart", async () => {
    clock = 3_000_000
    const p = proxy({
      perClient: { read: { rate: 1, burst: 1 }, submit: { rate: 1, burst: 1 } },
    })
    expect((await p.handle(...request("status", { ip: "x" }))).status).toBe(200)
    const post = request("tx", {
      ip: "x",
      method: "POST",
      body: "{}",
      headers: { "content-type": "application/json" },
    })
    expect((await p.handle(...post)).status).toBe(200)
  })

  test("a body over the limit is 413, whole or streamed; JSON only", async () => {
    const p = proxy({ maxBodyBytes: 10 })
    const json = { "content-type": "application/json" }
    expect(
      (
        await p.handle(
          ...request("tx", {
            method: "POST",
            body: "x".repeat(11),
            headers: json,
          })
        )
      ).status
    ).toBe(413)
    const stream = new ReadableStream({
      start(c) {
        c.enqueue(new TextEncoder().encode("x".repeat(8)))
        c.enqueue(new TextEncoder().encode("x".repeat(8)))
        c.close()
      },
    })
    const streamed = new Request("http://app.test/api/node/tx", {
      method: "POST",
      body: stream,
      headers: json,
      duplex: "half",
    } as RequestInit)
    expect((await p.handle(streamed, ["tx"])).status).toBe(413)
    expect(
      (await p.handle(...request("tx", { method: "POST", body: "x" }))).status
    ).toBe(415)
  })

  test("an answer over the limit is 502; a slow node is 504; no node is 502", async () => {
    expect(
      (
        await proxy({ maxResponseBytes: 1_000 }).handle(
          ...request("certificate/10")
        )
      ).status
    ).toBe(502)
    const slow = await proxy({ timeoutMs: 100 }).handle(...request("block/9"))
    expect(slow.status).toBe(504)
    const gone = await proxy({ upstream: "http://127.0.0.1:9" }).handle(
      ...request("status")
    )
    expect(gone.status).toBe(502)
  })

  test("the client key is the first X-Forwarded-For address", () => {
    const [r] = request("status", {
      headers: { "x-forwarded-for": " 9.9.9.9 , 10.0.0.1" },
    })
    expect(clientKey(r)).toBe("9.9.9.9")
    expect(clientKey(request("status")[0])).toBe("unknown")
  })
})
