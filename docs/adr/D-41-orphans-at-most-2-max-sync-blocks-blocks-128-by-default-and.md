---
id: D-41
title: Orphans: at most 2 × max_sync_blocks blocks (128 by default) and 64 MiB
status: accepted
date: 2026-11-03
deciders: [maintainer]
area: consensus
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - consensus/tests/tree::the_orphan_pool_is_bounded_in_blocks_and_bytes
  - consensus/tests/tree::fetches_are_bounded_queued_and_retried
  - consensus/tests/tree::one_unrequested_block_per_round
---

# D-41: Orphans: at most 2 × max_sync_blocks blocks (128 by default) and 64 MiB

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-03, from E2.3, the block tree. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Orphans: at most `2 × max_sync_blocks` blocks (128 by default) and 64 MiB. Fetches: at most 8 in flight, queued in the order blocks became wanted; a failed fetch goes to the back with a new `FetchId`. Fetched responses are processed newest first, so an ancestor response connects in one pass

## Consequences

Memory and outstanding requests are bounded; one ancestor response of `max_sync_blocks` always fits. Limits are local (`TreeLimits`), not consensus data.

## Confirmation

Checked by:

- `consensus/tests/tree::the_orphan_pool_is_bounded_in_blocks_and_bytes`
- `consensus/tests/tree::fetches_are_bounded_queued_and_retried`
- `consensus/tests/tree::one_unrequested_block_per_round`
