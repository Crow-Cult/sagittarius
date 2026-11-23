---
id: D-130
title: Certified checkpoint sync: at start-up, a node whose finalized tip is more than
status: accepted
date: 2026-11-07
deciders: [maintainer]
area: node
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - node/tests/certify::a_validator_far_behind_restarts_from_a_certified_checkpoint
  - node::checkpoint_sync::tests::a_checkpoint_offer_is_checked_in_every_part
  - storage/tests/store::a_certified_checkpoint_becomes_the_new_finalized_base
---

# D-130: Certified checkpoint sync: at start-up, a node whose finalized tip is more than

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-07, from E5.4, state certificates. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Only what the log's own text states:

- Snapshots travel in one message capped at 128 MiB A new or long-absent validator joins in seconds instead of replaying history;

## Decision

Certified checkpoint sync: at start-up, a node whose finalized tip is more than `snapshot_sync_gap` (default 1,000) blocks behind a peer's newest certified checkpoint fetches it: the certificate, the executor snapshot, and the finalized blocks from `W` below it to a batch tip with its commit proof. It checks the certificate, the commit proof, that the certified block is in the range, and that the snapshot recomputes to the certified root; then installs the range as its new finalized base (dropping older history), restores the snapshot, and continues by range sync. Snapshots travel in one message capped at 128 MiB

## Consequences

A new or long-absent validator joins in seconds instead of replaying history; the activity window (D-103) is kept so leader selection agrees. The safety journal is kept, so a resyncing validator cannot double-sign. Chunked transfer is a later improvement.

## Confirmation

Checked by:

- `node/tests/certify::a_validator_far_behind_restarts_from_a_certified_checkpoint`
- `node::checkpoint_sync::tests::a_checkpoint_offer_is_checked_in_every_part`
- `storage/tests/store::a_certified_checkpoint_becomes_the_new_finalized_base`
