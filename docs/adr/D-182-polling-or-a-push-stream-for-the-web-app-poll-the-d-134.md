---
id: D-182
title: The web app polls the node's read cursors first; a push stream waits until a screen needs it
status: proposed
date: 2026-11-23
deciders: [maintainer]
area: web
kind: code
refines: [D-134]
supersedes: []
superseded_by: []
enforced_by:
  - review
---

# D-182: The web app polls the node's read cursors first; a push stream waits until a screen needs it

## Context and problem

The market screens show the book, the trade tape and the user's orders as
blocks commit (about 100 to 150 a second on the baseline host). The node's
reads carry cursors (D-134) but there is no push stream. One of the three
"Unresolved choices" of the decision log. Decided in W1.1 (2026-11-23); `proposed` until the pull request that builds it, which accepts it and names its tests (D-187).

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

## Consequences

- Good: no node change; simple to reason about and to test.
- Bad: up to about half a second of staleness, and requests that return
  nothing new.

## Confirmation

The pull request that builds the screens (W1.4) names its tests.
