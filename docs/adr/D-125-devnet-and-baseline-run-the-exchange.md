---
id: D-125
title: Devnet and baseline run the exchange
status: accepted
date: 2026-11-07
deciders: [maintainer]
area: node
kind: infrastructure
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - scripts/devnet.py
  - scripts/bench.py
  - node/tests/mempool::the_load_generator_trades_on_the_exchange
---

# D-125: Devnet and baseline run the exchange

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-07, from E5.3, integration. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Devnet and baseline run the exchange: `genesis --exchange` writes a BTC/USDC market and funds load accounts (by generator seed and count) at genesis; the generator sends one order per transaction, half resting limit orders near the middle and half IOC takers of the same mean size, so the book stays bounded without cancels; every baseline target is rerun on it and the toy application stays selectable

## Consequences

The baseline measures the system that will ship. Clients learn order IDs only from receipts, so the open-loop generator does not cancel.

## Confirmation

Checked by:

- `scripts/devnet.py`
- `scripts/bench.py`
- `node/tests/mempool::the_load_generator_trades_on_the_exchange`
