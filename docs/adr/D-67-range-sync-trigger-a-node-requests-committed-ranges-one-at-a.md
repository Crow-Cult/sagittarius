---
id: D-67
title: Range-sync trigger: a node requests committed ranges, one at a time from rotating peers
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: consensus
kind: code
refines: [D-60]
supersedes: []
superseded_by: []
enforced_by:
  - consensus/tests/range_sync::a_far_proposal_starts_range_sync_and_ranges_commit_until_caught_up
  - consensus/tests/range_sync::a_range_without_a_valid_proof_commits_nothing_and_stops
---

# D-67: Range-sync trigger: a node requests committed ranges, one at a time from rotating peers

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from the D-60 design and the timeout fix. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-60](D-60-lagging-catch-up-in-m3-when-a-node-sees-certificates-beyond.md).

## Options considered

Not recorded when decided.

## Decision

Range-sync trigger (D-60): a node requests committed ranges, one at a time from rotating peers, when it sees a proposal more than `max_sync_blocks / 2` above its finalized tip. Blocks must chain from its finalized tip, the child's QC must verify, and the ordinary C1 check then commits them. A response that commits nothing stops range sync until a higher proposal appears

## Consequences

Any lag is recoverable through the normal commit path, and a fake height costs at most one request.

## Confirmation

Checked by:

- `consensus/tests/range_sync::a_far_proposal_starts_range_sync_and_ranges_commit_until_caught_up`
- `consensus/tests/range_sync::a_range_without_a_valid_proof_commits_nothing_and_stops`
