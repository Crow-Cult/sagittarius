---
id: D-92
title: Observability: structured logs through tracing
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: node
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - node::api::tests::metrics_are_prometheus_text
  - config::local::tests::log_levels_parse_case_insensitively
  - scripts/devnet.py
---

# D-92: Observability: structured logs through tracing

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E4.5, the node binary and operations. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Observability: structured logs through `tracing` (JSON or plain text, level from the configuration) for start-up, recovery, commits, view changes, timeouts, sync, and errors; Prometheus text exposition at `GET /metrics` on the node's HTTP endpoint (view, finalized and applied height, committed transactions, timeouts, mempool depth, peer queue drops, fetch failures, journal and halt state), written by hand without a metrics crate

## Consequences

Operators get searchable logs and scrapeable metrics with a small dependency footprint; nothing logs secrets.

## Confirmation

Checked by:

- `node::api::tests::metrics_are_prometheus_text`
- `config::local::tests::log_levels_parse_case_insensitively`
- `scripts/devnet.py`
