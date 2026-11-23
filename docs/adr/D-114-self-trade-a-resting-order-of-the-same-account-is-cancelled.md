---
id: D-114
title: Self-trade: a resting order of the same account is cancelled and matching continues
status: accepted
date: 2026-11-07
deciders: [maintainer]
area: orderbook
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - orderbook/tests/engine::a_self_trade_cancels_the_resting_order_and_matching_goes_on
---

# D-114: Self-trade: a resting order of the same account is cancelled and matching continues

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-07, from the M5 order-book specification. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Self-trade: a resting order of the same account is cancelled and matching continues; reported in the receipt as a zero-size fill

## Consequences

No wash fills are ever recorded; the most common exchange rule.

## Confirmation

Checked by:

- `orderbook/tests/engine::a_self_trade_cancels_the_resting_order_and_matching_goes_on`
