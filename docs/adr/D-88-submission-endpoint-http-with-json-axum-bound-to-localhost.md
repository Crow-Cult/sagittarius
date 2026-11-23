---
id: D-88
title: Submission endpoint: HTTP with JSON (axum), bound to localhost by default
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: node
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - node/tests/mempool::the_endpoint_reports_rejections_duplicates_and_unknowns
  - node/tests/mempool::submitted_transactions_commit_once_on_every_node
---

# D-88: Submission endpoint: HTTP with JSON (axum), bound to localhost by default

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E4.4, the mempool. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Submission endpoint: HTTP with JSON (`axum`), bound to localhost by default. `POST /tx` takes the canonical transaction in hex and returns its ID and admission result; `GET /tx/{id}` returns pending, committed (height and receipt) or unknown from a bounded index of recent commits; `GET /status` reports the node's view, finalized height, and mempool size

## Consequences

Usable with `curl` now and the base for wallets and an explorer later; not exposed beyond the host unless configured.

## Confirmation

Checked by:

- `node/tests/mempool::the_endpoint_reports_rejections_duplicates_and_unknowns`
- `node/tests/mempool::submitted_transactions_commit_once_on_every_node`
