---
id: D-108
title: Workload: at least max(256, rate / 8) fresh accounts per step
status: accepted
date: 2026-11-05
deciders: [maintainer]
area: node
kind: intent
refines: [D-95]
supersedes: []
superseded_by: []
enforced_by:
  - scripts/bench.py
---

# D-108: Workload: at least max(256, rate / 8) fresh accounts per step

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-05, from E4.9, throughput. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-95](D-95-workload-sagittarius-node-load-signs-toy-put-transactions.md).

## Options considered

Not recorded when decided.

## Decision

Workload (refines D-95): at least `max(256, rate / 8)` fresh accounts per step; each account always sends to the same validator, and each validator gets its batches in order; `POST /txs` reports which refusals may be retried (nonce window, sender full, pool full), and the generator resends those with back-off (200 ms doubling to 2 s) for up to 30 s after the last offer

## Consequences

Under the old workload one refusal stalled an account for the rest of the step, so overload looked like collapse. A real client sends its own nonces to one node in order and retries refusals.

## Confirmation

Checked by:

- `scripts/bench.py`
