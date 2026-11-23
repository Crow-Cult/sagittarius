---
id: D-115
title: Fees: per-market maker and taker rates in basis points (at most 1,000) set in genesis
status: accepted
date: 2026-11-07
deciders: [maintainer]
area: orderbook
kind: code
refines: [D-17]
supersedes: []
superseded_by: []
enforced_by:
  - orderbook/tests/engine::a_taker_fills_at_the_resting_price_pays_fees_and_rests_the_rest
  - orderbook/tests/engine::an_ask_taker_pays_the_fee_in_quote_and_the_maker_in_base
---

# D-115: Fees: per-market maker and taker rates in basis points (at most 1,000) set in genesis

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-07, from the M5 order-book specification. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-17](D-17-toy-transaction-envelope-ed25519-signed-account-id-domain.md).

## Options considered

Only what the log's own text states:

- spam is bounded by the D-86 sender lanes and the D-118 caps rather than gas.

## Decision

Fees (replaces D-17's no-fee rule): per-market maker and taker rates in basis points (at most 1,000) set in genesis, taken from the asset each side receives, `ceil(amount · bps / 10,000)`, credited to a genesis-named fee account; no per-transaction fee

## Consequences

Fee accounting is exact and conserves supply; spam is bounded by the D-86 sender lanes and the D-118 caps rather than gas.

## Confirmation

Checked by:

- `orderbook/tests/engine::a_taker_fills_at_the_resting_price_pays_fees_and_rests_the_rest`
- `orderbook/tests/engine::an_ask_taker_pays_the_fee_in_quote_and_the_maker_in_base`
