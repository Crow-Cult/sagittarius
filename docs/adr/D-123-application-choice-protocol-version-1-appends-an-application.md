---
id: D-123
title: Application choice: protocol version 1 appends an application section to the genesis
status: accepted
date: 2026-11-07
deciders: [maintainer]
area: execution
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - config::genesis::tests::an_exchange_genesis_is_version_1_and_round_trips
  - node/tests/reads::a_key_value_chain_has_no_order_book
---

# D-123: Application choice: protocol version 1 appends an application section to the genesis

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-07, from E5.3, integration. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Application choice: protocol version 1 appends an application section to the genesis config, `0x00` for the toy key-value executor or `0x01 ‖ ExchangeGenesis` for the spot exchange (assets, markets, balances, fee account, optional faucet key); the chain ID covers it. A version 0 genesis has no section and means the toy executor. The node and the simulator build whichever executor genesis names

## Consequences

One binary, and two nodes that disagree on the application are on different chains. Every existing vector, fixture and saved trace stays valid.

## Confirmation

Checked by:

- `config::genesis::tests::an_exchange_genesis_is_version_1_and_round_trips`
- `node/tests/reads::a_key_value_chain_has_no_order_book`
