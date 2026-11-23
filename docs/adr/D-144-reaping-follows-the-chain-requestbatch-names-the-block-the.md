---
id: D-144
title: Reaping follows the chain: RequestBatch names the block the proposal will extend
status: accepted
date: 2026-11-10
deciders: [maintainer]
area: mempool
kind: code
refines: [D-86]
supersedes: []
superseded_by: []
enforced_by:
  - mempool/tests/mempool::a_run_in_a_lost_proposal_is_reaped_again_not_skipped
  - mempool/tests/mempool::reaping_is_round_robin_contiguous_and_follows_the_chain
---

# D-144: Reaping follows the chain: RequestBatch names the block the proposal will extend

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-10, from the E5.6 findings. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-86](D-86-mempool-per-sender-nonce-lanes.md).

## Options considered

Not recorded when decided.

## Decision

Reaping follows the chain (E5.6 finding 3; refines D-86): `RequestBatch` names the block the proposal will extend (the `high_qc` block when asked); the node passes the payloads of that block's uncommitted chain, oldest first, and the mempool reaps each sender's contiguous held nonces after those the chain carries, counted as execution counts them (an entry for the expected nonce advances it). In-flight marks no longer hold transactions back from reaping; they are reported by `/tx` and protect transactions from eviction. A parent not yet known, or one that changes before the block is built, can make a payload repeat a nonce (a stale receipt), never skip one

## Consequences

Holding in-flight transactions back held them back from blocks on other branches too: when the proposal holding a sender's run was lost, the next leader proposed the nonces after it, and they executed with gapped receipts. A payload that continues its own chain leaves no gap an honest leader made; a Byzantine leader can already leave one with a future nonce.

## Confirmation

Checked by:

- `mempool/tests/mempool::a_run_in_a_lost_proposal_is_reaped_again_not_skipped`
- `mempool/tests/mempool::reaping_is_round_robin_contiguous_and_follows_the_chain`
