---
id: D-85
title: Recovery and retention: nodes keep every finalized block (pruning drops only forks)
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: storage
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - node/tests/sync::a_killed_node_restarts_at_its_tip_and_lock
  - storage/tests/store::the_store_keeps_the_block_store_contract_across_reopening
---

# D-85: Recovery and retention: nodes keep every finalized block (pruning drops only forks)

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E4.3, sync and recovery. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Recovery and retention: nodes keep every finalized block (pruning drops only forks), so any node can sync a newcomer from genesis. Start-up order: lock the data directory, recover the safety rules from the journal (certificates verified again), open the block store (tip checked against its proof), rebuild the toy executor by replaying finalized blocks through anchored ranges, root the reducer at the store's tip, then `Start`. No checkpoint sync until certified state roots (M5)

## Consequences

A restart returns to the durable tip and lock with nothing trusted from disk unverified; history needed for catch-up is never discarded.

## Confirmation

Checked by:

- `node/tests/sync::a_killed_node_restarts_at_its_tip_and_lock`
- `storage/tests/store::the_store_keeps_the_block_store_contract_across_reopening`
