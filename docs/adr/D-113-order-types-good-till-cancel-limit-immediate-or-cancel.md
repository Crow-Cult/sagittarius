---
id: D-113
title: Order types: good-till-cancel limit, immediate-or-cancel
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
  - orderbook/tests/engine::caps_limit_resting_orders_but_not_ioc
  - orderbook/tests/model::engine_and_naive_model_agree
---

# D-113: Order types: good-till-cancel limit, immediate-or-cancel

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-07, from the M5 order-book specification. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Order types: good-till-cancel limit, immediate-or-cancel (a market order is an IOC with a worst price), post-only (rejected if it would cross), cancel by order ID; an order's ID is `height ‖ tx_index ‖ action_index`, which is also its time priority

## Consequences

Covers makers and takers without unbounded market orders; cancel-replace and expiry are later additions.

## Confirmation

Checked by:

- `orderbook/tests/engine::post_only_rests_before_takers_of_the_same_block`
- `orderbook/tests/engine::caps_limit_resting_orders_but_not_ioc`
- `orderbook/tests/model::engine_and_naive_model_agree`
