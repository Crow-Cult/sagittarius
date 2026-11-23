---
id: D-60
title: Lagging catch-up in M3: when a node sees certificates beyond its committed tip and the
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: consensus
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - sim/tests/sync::a_node_hundreds_of_blocks_behind_catches_up_through_ranges
  - consensus/tests/range_sync::a_far_proposal_starts_range_sync_and_ranges_commit_until_caught_up
  - node/tests/sync::a_node_started_late_syncs_from_genesis_by_ranges
---

# D-60: Lagging catch-up in M3: when a node sees certificates beyond its committed tip and the

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E3.1 to E3.4. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Lagging catch-up in M3: when a node sees certificates beyond its committed tip and the missing blocks lie outside the peers' sync window, it requests committed ranges. Peers serve them from the block store with the C1 commit proof (the tip's QC and its child's QC in the next view). The reducer verifies the proof, checks that the chain extends its finalized tip, and re-roots the tree. This pulls the core of E4.3 into M3; transport and retries stay in M4

## Consequences

A node any distance behind can rejoin, and the simulator proves the sync path deterministically before networking exists.

## Confirmation

Checked by:

- `sim/tests/sync::a_node_hundreds_of_blocks_behind_catches_up_through_ranges`
- `consensus/tests/range_sync::a_far_proposal_starts_range_sync_and_ranges_commit_until_caught_up`
- `node/tests/sync::a_node_started_late_syncs_from_genesis_by_ranges`
