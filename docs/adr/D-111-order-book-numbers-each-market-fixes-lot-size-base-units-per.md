---
id: D-111
title: Order-book numbers: each market fixes lot_size (base units per lot) and tick_value
status: accepted
date: 2026-11-07
deciders: [maintainer]
area: orderbook
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - orderbook/tests/model::engine_and_naive_model_agree
  - orderbook/tests/vectors::orderbook_vectors_match_the_independent_generator
---

# D-111: Order-book numbers: each market fixes lot_size (base units per lot) and tick_value

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-07, from the M5 order-book specification. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Order-book numbers: each market fixes `lot_size` (base units per lot) and `tick_value` (quote units per lot per tick); prices are `u64` ticks, sizes `u64` lots, balances `u64` base units; `base(q) = q · lot_size` and `quote(p, q) = p · q · tick_value` are computed in `u128` and an order whose amounts do not fit `u64` is rejected

## Consequences

Notional is exact with no division; fees are the only rounding. Total supply per asset is capped at `u64::MAX`, so no balance can overflow. See [`orderbook.md`](orderbook.md).

## Confirmation

Checked by:

- `orderbook/tests/model::engine_and_naive_model_agree`
- `orderbook/tests/vectors::orderbook_vectors_match_the_independent_generator`
