---
id: D-121
title: Verification of the engine: property tests drive random action streams through the engine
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

# D-121: Verification of the engine: property tests drive random action streams through the engine

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-07, from E5.2, the engine. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Only what the log's own text states:

- Verification of the engine: property tests drive random action streams through the engine and a deliberately naive model (linear scans over a vector of orders) and require identical results and state, plus the invariants of [`orderbook.

## Decision

Verification of the engine: property tests drive random action streams through the engine and a deliberately naive model (linear scans over a vector of orders) and require identical results and state, plus the invariants of [`orderbook.md`](orderbook.md); the Python generator adds golden vectors for the body, receipts, state elements, accumulator and hand-built matching scenarios

## Consequences

Two implementations agreeing on random input catches priority and settlement mistakes that invariants alone miss; the vectors pin every byte for E5.3 and other clients.

## Confirmation

Checked by:

- `orderbook/tests/model::engine_and_naive_model_agree`
- `orderbook/tests/vectors::orderbook_vectors_match_the_independent_generator`
