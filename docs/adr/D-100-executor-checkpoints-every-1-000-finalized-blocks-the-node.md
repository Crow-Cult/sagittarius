---
id: D-100
title: Executor checkpoints: every 1,000 finalized blocks the node writes the executor's snapshot
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: node
kind: code
refines: [D-85]
supersedes: []
superseded_by: []
enforced_by:
  - node/tests/checkpoint::a_restart_resumes_from_the_newest_valid_checkpoint
  - storage/tests/store::snapshots_are_kept_newest_first_at_finalized_heights
  - execution/tests/executor::a_restored_snapshot_continues_with_the_same_roots_and_bad_ones_are_refused
---

# D-100: Executor checkpoints: every 1,000 finalized blocks the node writes the executor's snapshot

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E4.7, the fixes for the baseline misses. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-85](D-85-recovery-and-retention-nodes-keep-every-finalized-block.md).

## Options considered

Not recorded when decided.

## Decision

Executor checkpoints (refines D-85): every 1,000 finalized blocks the node writes the executor's snapshot (versioned canonical bytes, with the height, block ID, and root) to the block store in one durable transaction. Restart loads the newest snapshot, checks that its block ID is the finalized block at its height and that its root recomputes from its contents, and replays only later blocks. The `Executor` contract gains `snapshot` and `restore`

## Consequences

Restart time is bounded by the checkpoint interval, not by history; a corrupt or stale snapshot is refused, and replay from genesis remains the fallback.

## Confirmation

Checked by:

- `node/tests/checkpoint::a_restart_resumes_from_the_newest_valid_checkpoint`
- `storage/tests/store::snapshots_are_kept_newest_first_at_finalized_heights`
- `execution/tests/executor::a_restored_snapshot_continues_with_the_same_roots_and_bad_ones_are_refused`
