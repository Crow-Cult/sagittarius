---
id: D-46
title: C1 runs on every block that becomes both stored and certified
status: accepted
date: 2026-11-03
deciders: [maintainer]
area: consensus
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - consensus/tests/traces::a_commit_waits_for_missing_ancestors_and_fires_when_they_arrive
  - consensus/tests/traces::commits_follow_consecutive_certificates_and_include_ancestors_in_height_order
  - consensus/tests/reducer::finality_acknowledged_out_of_order_waits_for_the_earlier_batch
---

# D-46: C1 runs on every block that becomes both stored and certified

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-03, from E2.4, the reducer. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

C1 runs on every block that becomes both stored and certified, so a commit waits for missing ancestors and fires when they arrive. Finality batches are persisted strictly in order (a later acknowledgment waits), `ApplyCommitted` follows only the batch's `FinalityPersisted`, and the tree is pruned after each batch, keeping `max_sync_blocks` committed blocks plus the locked and `high_qc` blocks. `FinalityRecord` holds the blocks and both certificates of the two-chain rule

## Consequences

Finality is never applied out of order or twice; a node keeps enough history to answer sync requests for one window.

## Confirmation

Checked by:

- `consensus/tests/traces::a_commit_waits_for_missing_ancestors_and_fires_when_they_arrive`
- `consensus/tests/traces::commits_follow_consecutive_certificates_and_include_ancestors_in_height_order`
- `consensus/tests/reducer::finality_acknowledged_out_of_order_waits_for_the_earlier_batch`
