---
id: D-116
title: Assets and deposits: assets and initial balances in the application genesis
status: accepted
date: 2026-11-07
deciders: [maintainer]
area: orderbook
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - orderbook/tests/engine::transfers_and_the_faucet_conserve_supply
  - orderbook/tests/executor::the_faucet_mints_and_the_cursor_is_idempotent
---

# D-116: Assets and deposits: assets and initial balances in the application genesis

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-07, from the M5 order-book specification. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Assets and deposits: assets and initial balances in the application genesis; on the devnet one genesis-named faucet key may sign `Mint`; any account may `Transfer` available funds

## Consequences

Funds for tests and the bench without a bridge; the faucet is the only minting privilege and a bridge replaces it later.

## Confirmation

Checked by:

- `orderbook/tests/engine::transfers_and_the_faucet_conserve_supply`
- `orderbook/tests/executor::the_faucet_mints_and_the_cursor_is_idempotent`
