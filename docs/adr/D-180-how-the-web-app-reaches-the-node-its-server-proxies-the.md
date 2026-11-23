---
id: D-180
title: The web app reaches the node through its own server, and the node's API stays on localhost
status: proposed
date: 2026-11-23
deciders: [maintainer]
area: web
kind: infrastructure
refines: [D-88]
supersedes: []
superseded_by: []
enforced_by:
  - review
---

# D-180: The web app reaches the node through its own server, and the node's API stays on localhost

## Context and problem

The browser app (W1) reads books, trades, accounts and transaction status
from a node and submits signed transactions to it. The node's HTTP API binds
to localhost by default and has no cross-origin policy (D-88), because it
was written for operators and the devnet scripts. One of the three
"Unresolved choices" of the decision log, moved here in E7.2. Decided in W1.1 (2026-11-23); `proposed` until the pull request that builds it, which accepts it and names its tests (D-187).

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
`/metrics`. Each handler bounds the request body and the time
it waits, and passes the node's status code and body through. The browser
never learns the node's address.

## Consequences

- Good: no node change; the operator API stays private; the proxy is the
  one place for rate limits and, later, caching.
- Bad: one more hop per request and a server process to run beside the
  node; the proxy must track the node's endpoints.

## Confirmation

The pull request that builds it (W1.3) names its tests: an allowlist test
(forwarded and refused paths) and request limits.
