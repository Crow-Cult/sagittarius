---
id: D-112
title: In-block order: signatures, nonces and bodies are admitted in block order
status: accepted
date: 2026-11-07
deciders: [maintainer]
area: orderbook
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - orderbook/tests/engine::post_only_rests_before_takers_of_the_same_block
  - orderbook/tests/engine::cancels_run_before_takers_of_the_same_block
  - orderbook/tests/model::engine_and_naive_model_agree
---

# D-112: In-block order: signatures, nonces and bodies are admitted in block order

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-07, from the M5 order-book specification. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

In-block order: signatures, nonces and bodies are admitted in block order, then actions run in phases, each in block order: mints, transfers and cancels; then post-only orders; then GTC and IOC orders

## Consequences

Makers can pull or refresh quotes before a taker in the same block reaches them, which removes the cheapest front-running; the leader still orders takers among themselves. A per-block batch auction stays a later protocol version. Actions in one transaction are not atomic.

## Confirmation

Checked by:

- `orderbook/tests/engine::post_only_rests_before_takers_of_the_same_block`
- `orderbook/tests/engine::cancels_run_before_takers_of_the_same_block`
- `orderbook/tests/model::engine_and_naive_model_agree`
