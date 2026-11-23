---
id: D-143
title: Mempool expiry and eviction cost
status: accepted
date: 2026-11-10
deciders: [maintainer]
area: mempool
kind: code
refines: [D-110]
supersedes: []
superseded_by: []
enforced_by:
  - mempool/tests/mempool::a_transaction_waiting_behind_a_gap_expires
  - mempool/tests/mempool::invariants_hold_under_any_sequence
---

# D-143: Mempool expiry and eviction cost

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-10, from the E5.6 findings. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-110](D-110-mempool-overload-a-sender-s-ready-transactions.md).

## Options considered

Not recorded when decided.

## Decision

Mempool expiry and eviction cost (E5.6 finding 1; refines D-110): a transaction still waiting behind a nonce gap `waiting_views` views after its admission (default 1,000, a local setting) leaves the pool, counted in the views the node supplies (D-89); ready and in-flight transactions never expire. Each sender's waiting transactions are summarized in an ordered index, updated whenever its lane changes, so a full pool finds its eviction victim in O(log n) and the room eviction could free in O(1); the victim rule is unchanged

## Consequences

After an overload, gaps whose transactions the clients had given up on never filled, so pools stayed at their cap, and every ready admission scanned all 10,000 entries for a victim (about 120 µs per admission against 57 µs, measured); a sender of gapped transactions could hold honest admission there. With both changes the baseline's recovery step passes (inclusion p99 213 ms, from 2,780 ms).

## Confirmation

Checked by:

- `mempool/tests/mempool::a_transaction_waiting_behind_a_gap_expires`
- `mempool/tests/mempool::invariants_hold_under_any_sequence`
