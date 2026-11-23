---
id: D-126
title: Simulator coverage of the exchange
status: accepted
date: 2026-11-07
deciders: [maintainer]
area: simulator
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - sim/tests/exchange::clients_trade_and_every_node_holds_the_same_book
---

# D-126: Simulator coverage of the exchange

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-07, from E5.3, integration. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Simulator coverage of the exchange: clients send signed order transactions on an exchange genesis; scenarios (healthy, crashes with restart, lagging recovery, a Byzantine leader) require equal state roots at equal heights at every node and the engine invariants after every block, and join the M3 report; existing toy scenarios and traces are unchanged

## Consequences

Agreement, replay and recovery of the order book are shown under the same faults as consensus.

## Confirmation

Checked by:

- `sim/tests/exchange::clients_trade_and_every_node_holds_the_same_book`
