---
id: D-87
title: Dissemination: a node forwards each newly admitted transaction once to every validator
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: mempool
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - node/tests/mempool::submitted_transactions_commit_once_on_every_node
---

# D-87: Dissemination: a node forwards each newly admitted transaction once to every validator

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E4.4, the mempool. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Dissemination: a node forwards each newly admitted transaction once to every validator, batched about every Δ/2, in a new wire message `Transactions` (`ConsensusMsg` tag 0x07: a counted list of canonical transactions, capped like a block payload). Receivers admit by the same rules and do not forward again. The reducer ignores the message; the runtime handles it

## Consequences

Every leader sees a transaction about one delay after it is submitted, with bounded fan-out and no forwarding loops.

## Confirmation

Checked by:

- `node/tests/mempool::submitted_transactions_commit_once_on_every_node`
