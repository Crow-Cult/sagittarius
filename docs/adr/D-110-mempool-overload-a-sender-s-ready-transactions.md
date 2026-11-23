---
id: D-110
title: Mempool overload: a sender's ready transactions
status: accepted
date: 2026-11-05
deciders: [maintainer]
area: mempool
kind: code
refines: [D-86]
supersedes: []
superseded_by: []
enforced_by:
  - mempool/tests/mempool::a_full_pool_evicts_only_transactions_waiting_behind_a_gap
  - mempool/tests/mempool::invariants_hold_under_any_sequence
---

# D-110: Mempool overload: a sender's ready transactions

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-05, from E4.9, throughput. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-86](D-86-mempool-per-sender-nonce-lanes.md).

## Options considered

Not recorded when decided.

## Decision

Mempool overload (refines D-86): a sender's ready transactions (the contiguous run from its committed nonce) are never evicted; a ready newcomer evicts the highest waiting nonce of the sender with the most waiting (not in flight); a waiting newcomer evicts nothing and is refused. Refusals that need no signature (stale, window, nonce taken, sender full, no room) come before the signature check. The baseline overloads the cluster and then requires a step at half the sustained rate to pass

## Consequences

Before, eviction could drop an admitted ready transaction, leaving a nonce gap that stranded everything after it; pools filled with such transactions and client load stopped committing. Cheap refusals keep overload from spending the capacity it exceeds.

## Confirmation

Checked by:

- `mempool/tests/mempool::a_full_pool_evicts_only_transactions_waiting_behind_a_gap`
- `mempool/tests/mempool::invariants_hold_under_any_sequence`
