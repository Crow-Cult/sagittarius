---
id: D-180
title: The web app reaches the node through its own server, and the node's API stays on localhost
status: accepted
date: 2026-11-23
deciders: [maintainer]
area: web
kind: infrastructure
refines: [D-88]
supersedes: []
superseded_by: []
enforced_by:
  - web/app/lib/node-proxy.test.ts
---

# D-180: The web app reaches the node through its own server, and the node's API stays on localhost

## Context and problem

The browser app (W1) reads books, trades, accounts and transaction status
from a node and submits signed transactions to it. The node's HTTP API binds
to localhost by default and has no cross-origin policy (D-88), because it
was written for operators and the devnet scripts. One of the three
"Unresolved choices" of the decision log, moved here in E7.2; decided in
W1.1 and built in W1.3 (2026-11-23).

## Options considered

1. **The app's server proxies the node's API.** Next.js route handlers
   forward an allowlist of endpoints to the node on localhost, with request
   limits. The node stays as it is; one more hop per request.
2. **The browser calls the node directly.** The API binds beyond
   localhost and gains a CORS policy and its own limits. Fewer parts, but the
   node's operator API faces the internet, reversing D-88's posture.

## Decision

Option 1. `web/app` serves, under its own origin, route handlers that
forward to one node's API (address from the app's server configuration,
default `127.0.0.1:26700`): the read endpoints the screens use (`/status`,
`/markets`, `/book/{market}`, `/trades/{market}`, `/account/{id}` with its
`/orders` and `/trades`, `/order/{height}/{tx}/{action}`, `/block/{height}`,
`/certificate/{height}`, `/tx/{id}`) and `POST /tx`. Nothing else is
forwarded: not `/txs`, `/set-change`, `/validators`, `/samples` or
`/metrics`. The browser never learns the node's address.

One catch-all route, `web/app/app/api/node/[...path]/route.ts`, hands every
request to `web/app/lib/node-proxy.ts`: a table of methods and anchored path
patterns, each with the query parameters it accepts and a pattern for each
value. The upstream URL is built from the checked path and query and the
configured origin (`SAGITTARIUS_NODE_API`, default `http://127.0.0.1:26700`),
never from the raw request; no request header is forwarded; redirects are
refused. Limits: token buckets per client and in total, reads 50 a second
with bursts of 100 per client (500 and 1,000 in total) and submissions 20
and 40 (200 and 400); a request body of at most 256 KiB, JSON only; an
answer of at most 4 MiB; 5 s for the node. Answers: 404 outside the
allowlist, 405 for another method, 400 for a query it does not accept, 429
with `Retry-After`, 413, 415, 502 when the node is unreachable or its answer
too large, 504 when it is slow; otherwise the node's status and body, with
`Cache-Control: no-store`. Counts live in memory, per server instance, and
the per-client key is the first `X-Forwarded-For` address, which a client
can set unless a trusted proxy in front of the app overwrites it: enough for
the devnet, not for a public deployment.

## Consequences

- Good: no node change; the operator API stays private; the proxy is the
  one place for rate limits and, later, caching.
- Bad: one more hop per request and a server process to run beside the
  node; the proxy must track the node's endpoints.
- Bad: in-memory limits and a client key from `X-Forwarded-For` are a
  devnet arrangement; a public deployment needs a trusted front proxy and
  shared counts.

## Confirmation

`web/app/lib/node-proxy.test.ts`, against a local stand-in for the node:
every allowed path and the submission forwarded with their checked query,
the node's status and body passed through, 13 other paths and 6 bad queries
refused without reaching the node, request headers not forwarded, each limit
(per client, in total, reads and submissions apart, bodies whole or
streamed, answer size, timeout, no node). `web/app/scripts/devnet-smoke.ts`
runs the same path against a devnet, through the proxy in process or a
running app: read, sign and submit a resting ask, see it rest, cancel it.
