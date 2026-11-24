---
id: D-200
title: The landing page lives at / in its own route group, reading only through the SDK, until it moves to its own site
status: accepted
date: 2026-11-24
deciders: [maintainer]
area: web
kind: code
refines: [D-191, D-180]
supersedes: []
superseded_by: []
enforced_by:
  - web/e2e/tests/landing.spec.ts
  - web/app/components/landing/live-strip.test.tsx
---

# D-200: The landing page lives at / in its own route group, reading only through the SDK, until it moves to its own site

## Context and problem

W2 adds a landing page before M8: visitors should arrive at a page that says
what the exchange is and shows the network running, not at the trading
screens. The landing will later move to its own site, apart from the app.
Until W2, `/` was the markets overview.

## Options considered

For the route: the landing at `/` and the overview at `/markets`, or the
overview kept at `/` and the landing at `/about`. For content: the product
with live data from the devnet; a static marketing page; a page for
developers. For the code: its own route group and components with a
narrow set of imports; or one page in the app's layout using its parts.

## Decision

`/` is the landing; the markets overview moves to `/markets`, beside
`/markets/[id]`, and the app's header links there. The trading screens are
the `(app)` route group with their header; the landing is the `(landing)`
route group with its own header and footer, and its components live in
`web/app/components/landing/`. The landing reads the network only through
the SDK's `NodeClient` and the `/api/node` proxy (D-180), in its own data
module, and may import nothing of the app but the shared UI kit
(`components/ui`, `lib/utils`): an ESLint rule in `web/app/eslint.config.mjs`
refuses anything else, including relative paths out of its folder. Moving
the landing out is moving those two folders and setting `NODE_API_BASE`.

It shows the pitch and its calls to action, the devnet live (finalized and
certified heights, the epoch, the last price and the latest trades, polled
once a second and never in a hidden tab), how a trade becomes final in
seven steps, what a trader can check, what is true today, the evidence, the
roadmap, and a footer. When the node does not answer, it says so instead of
showing figures.

## Consequences

- Good: visitors meet the product before the trading screens, with figures
  from the chain itself.
- Good: the boundary is enforced, so the later split is mechanical.
- Bad: links to the old overview at `/` now reach the landing, one click
  from the markets.
- Bad: when it moves out, the landing needs its own query provider and a
  way to reach a node's API.

## Confirmation

`web/e2e/tests/landing.spec.ts`: the title, the sections and the devnet
note; the finalized height moving, certified trailing it, and both within
reach of the node's own status; the links into the app and to the code; the
anchors; the skip link and the keyboard path into the app.
`web/app/components/landing/live-strip.test.tsx` and `cursor.test.ts`: the
figures, how far certification trails, no trades yet, the node down, the
newest trade first. `a11y.spec.ts`, `trade.spec.ts` (the ticker shows the
trade the two browsers made) and `restart.spec.ts` (the landing while the
node is down) scan it with axe. Deliberate faults caught: three imports out
of the landing (lint), six in the strip and its ordering, and in the built
app the call to action, the polling and the app's link to the markets.
