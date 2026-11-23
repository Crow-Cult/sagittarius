---
id: D-182
title: Polling or a push stream for the web app: poll the D-134 cursors first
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

# D-182: Polling or a push stream for the web app: poll the D-134 cursors first

## Context and problem

Polling or a push stream for the web app (W1.1); deadline: before W1.4. One of the three "Unresolved choices" of the [decision log](../decisions.md),
moved here as a `proposed` record in E7.2 (D-179). The web track (W1) decides it
in W1.1; until then this record holds the leaning, not a decision.

## Options considered

1. **Poll the D-134 cursors** first.
2. **Server-sent events** (W1.3), added when the screens need lower latency.

## Decision

Proposed, from the log: Open. Leaning: poll the D-134 cursors first; add server-sent events (W1.3) when the screens need lower latency.

## Consequences

Not recorded yet; W1.1 fills them in when the record is accepted or rejected.

## Confirmation

Review until W1 builds it; the record names its tests when it is accepted.
