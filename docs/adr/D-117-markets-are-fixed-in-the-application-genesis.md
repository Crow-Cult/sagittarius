---
id: D-117
title: Markets are fixed in the application genesis
status: accepted
date: 2026-11-07
deciders: [maintainer]
area: orderbook
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - orderbook/tests/vectors::every_golden_encoding_is_the_only_encoding_of_its_value
  - config::genesis::tests::an_exchange_needs_version_1_and_a_valid_exchange
---

# D-117: Markets are fixed in the application genesis

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-07, from the M5 order-book specification. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Markets are fixed in the application genesis (base, quote, lot, tick value, minimum size, fees); the application genesis is a trailing section of the genesis config in a new protocol version, so the chain ID covers it, while version 0 keeps the toy executor

## Consequences

No governance rules in M5; existing vectors and simulator scenarios stay valid.

## Confirmation

Checked by:

- `orderbook/tests/vectors::every_golden_encoding_is_the_only_encoding_of_its_value`
- `config::genesis::tests::an_exchange_needs_version_1_and_a_valid_exchange`
