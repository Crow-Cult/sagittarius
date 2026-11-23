---
id: D-118
title: Bounds: orders are fully collateralized
status: accepted
date: 2026-11-07
deciders: [maintainer]
area: orderbook
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - orderbook/tests/engine::caps_limit_resting_orders_but_not_ioc
  - orderbook/tests/engine::the_match_limit_cancels_the_remainder
  - orderbook/tests/engine::rejected_actions_change_nothing
---

# D-118: Bounds: orders are fully collateralized

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-07, from the M5 order-book specification. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Bounds: orders are fully collateralized (funds locked on placement, released exactly on fill or cancel); at most 1,000 open orders per account and 100,000 per market side, and a per-market minimum size; one order touches at most 1,000 resting orders, after which its remainder is cancelled

## Consequences

State per node grows only with locked funds and capped order counts; a single taker cannot make one block's execution or receipt unbounded, and the book never rests crossed.

## Confirmation

Checked by:

- `orderbook/tests/engine::caps_limit_resting_orders_but_not_ioc`
- `orderbook/tests/engine::the_match_limit_cancels_the_remainder`
- `orderbook/tests/engine::rejected_actions_change_nothing`
