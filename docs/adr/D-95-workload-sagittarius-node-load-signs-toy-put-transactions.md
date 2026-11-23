---
id: D-95
title: Workload: sagittarius-node load signs toy put transactions
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: node
kind: intent
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - scripts/bench.py
  - node/tests/mempool::the_load_generator_feeds_batches_and_nodes_record_samples
---

# D-95: Workload: sagittarius-node load signs toy put transactions

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E4.6, the baseline. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Workload: `sagittarius-node load` signs toy put transactions (about 150 bytes) from 256 accounts and sends them open-loop at a fixed rate, spread across all validators through a new batch route, `POST /txs`. Rates step up (500, 1,000, 2,000, 4,000 tx/s, and so on) until a target fails or the backlog grows

## Consequences

Open-loop load exposes queueing; batching keeps HTTP from being the bottleneck being measured.

## Confirmation

Checked by:

- `scripts/bench.py`
- `node/tests/mempool::the_load_generator_feeds_batches_and_nodes_record_samples`
