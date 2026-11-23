---
id: D-182
title: The web app polls the node's read cursors first; a push stream waits until a screen needs it
status: accepted
date: 2026-11-23
deciders: [maintainer]
area: web
kind: code
refines: [D-134]
supersedes: []
superseded_by: []
enforced_by:
  - web/app/lib/market-data.test.ts
---

# D-182: The web app polls the node's read cursors first; a push stream waits until a screen needs it

## Context and problem

The market screens show the book, the trade tape and the user's orders as
blocks commit (about 100 to 150 a second on the baseline host). The node's
reads carry cursors (D-134) but there is no push stream. One of the three
"Unresolved choices" of the decision log; decided in W1.1 and built in
W1.4 (2026-11-23).

## Options considered

1. **Poll the D-134 cursors** through the proxy, about every 500 ms per
   screen, asking only for what changed since the last cursor.
2. **Server-sent events now** (W1.3): a node change and buffers per client
   before any screen exists.

## Decision

Option 1: the screens poll, through the D-180 proxy, about every 500 ms,
and pause while the tab is hidden. Server-sent events (W1.3) are built only
when a screen measurably needs lower latency or the polling load matters,
with that measurement in their record.

As built (W1.4, D-194): every polled read uses `polled` from
`web/app/lib/market-data.ts`, TanStack Query's `refetchInterval` of
`POLL_MS` (500) with `refetchIntervalInBackground: false`, so a hidden tab
stops polling. The trade tape asks for the newest fills once, then only for
fills after the last cursor it holds (D-134), merging pages without repeats
and noting a gap when the node reports one. A market page polls four reads
(book, top of book, tape, markets rarely), well inside the proxy's
per-client limit (D-180).

## Consequences

- Good: no node change; simple to reason about and to test.
- Bad: up to about half a second of staleness, and requests that return
  nothing new.

## Confirmation

`web/app/lib/market-data.test.ts`: the interval and the hidden-tab rule,
the tape's cursor merge (order, repeats, bound, gaps).
