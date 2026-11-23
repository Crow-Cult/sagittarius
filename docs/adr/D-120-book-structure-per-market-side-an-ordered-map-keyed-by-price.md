---
id: D-120
title: Book structure: per market side an ordered map keyed by (price, order ID)
status: accepted
date: 2026-11-07
deciders: [maintainer]
area: orderbook
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - orderbook/tests/engine::best_price_first_then_oldest
  - orderbook/tests/model::engine_and_naive_model_agree
---

# D-120: Book structure: per market side an ordered map keyed by (price, order ID)

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-07, from E5.2, the engine. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Book structure: per market side an ordered map keyed by `(price, order ID)` (bids by descending price), an order index by ID, and per-price depth totals

## Consequences

O(log n) placement, cancel and best-price access with deterministic iteration and a direct snapshot order; far above the consensus rate without an arena.

## Confirmation

Checked by:

- `orderbook/tests/engine::best_price_first_then_oldest`
- `orderbook/tests/model::engine_and_naive_model_agree`
