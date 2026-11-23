---
id: D-83
title: Serving committed ranges: one pure function over the BlockStore trait
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: consensus
kind: code
refines: [D-66, D-76]
supersedes: []
superseded_by: []
enforced_by:
  - consensus::sync::tests::a_range_ends_at_a_batch_tip_followed_by_its_child
  - node/tests/sync::a_node_started_late_syncs_from_genesis_by_ranges
---

# D-83: Serving committed ranges: one pure function over the BlockStore trait

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E4.3, sync and recovery. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-66](D-66-serving-committed-ranges-the-reducer-answers-ancestor.md), [D-76](D-76-frames-u32-length-plus-one-canonical-consensusmsg-checked.md).

## Options considered

Not recorded when decided.

## Decision

Serving committed ranges (D-66, D-76): one pure function over the `BlockStore` trait, in `sagittarius-consensus`, used by the simulator and the node. `BlockStore` gains `finalized_range(from, to)` with a block-by-block default; the durable store answers it with one anchored read (D-80)

## Consequences

One implementation of the wire contract, tested in both worlds; a 64-block range costs two QC checks on disk.

## Confirmation

Checked by:

- `consensus::sync::tests::a_range_ends_at_a_batch_tip_followed_by_its_child`
- `node/tests/sync::a_node_started_late_syncs_from_genesis_by_ranges`
