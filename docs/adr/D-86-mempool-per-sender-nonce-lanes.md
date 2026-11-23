---
id: D-86
title: Mempool: per-sender nonce lanes
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: mempool
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - mempool/tests/mempool::admission_checks_encoding_signature_nonce_window_and_duplicates
  - mempool/tests/mempool::reaping_is_round_robin_contiguous_and_follows_the_chain
  - mempool/tests/mempool::invariants_hold_under_any_sequence
---

# D-86: Mempool: per-sender nonce lanes

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E4.4, the mempool. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Only what the log's own text states:

- blocks carry executable runs instead of stale or gapped entries;

## Decision

Mempool: per-sender nonce lanes. Admission checks size and signature (D-17), drops duplicate transaction IDs, keeps the first transaction seen for a sender and nonce, and accepts nonces from the sender's committed next nonce up to 64 ahead. A leader reaps round-robin across senders, only contiguous nonces from each sender's next unreserved nonce; reaped transactions, and those seen in another leader's proposal (remembered even before gossip delivers them), are held in flight until they commit or 8 views pass, then become eligible again. Bounds: 10,000 transactions and 64 MiB in total, 64 per sender; when full, the highest nonce of the sender with the most transactions is evicted (if it is not the newcomer's own lower nonce). Committed nonces clear each lane

## Consequences

Without fees, fairness is per sender; blocks carry executable runs instead of stale or gapped entries; pipelined leaders do not re-propose transactions already in flight; spam from one key cannot fill the pool.

## Confirmation

Checked by:

- `mempool/tests/mempool::admission_checks_encoding_signature_nonce_window_and_duplicates`
- `mempool/tests/mempool::reaping_is_round_robin_contiguous_and_follows_the_chain`
- `mempool/tests/mempool::invariants_hold_under_any_sequence`
