---
id: D-171
title: Epoch proofs in checkpoint sync
status: accepted
date: 2026-11-22
deciders: [maintainer]
area: node
kind: code
refines: [D-130, D-152]
supersedes: []
superseded_by: []
enforced_by:
  - node/tests/followers::a_checkpoint_in_a_later_epoch_is_proven_from_genesis
  - storage/tests/epochs::epoch_proofs_are_kept_and_a_conflicting_one_is_refused
  - node::checkpoint_sync::tests::an_offer_in_a_later_epoch_is_proven_link_by_link
---

# D-171: Epoch proofs in checkpoint sync

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-22, from E6.4, membership, checkpoints and followers. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-130](D-130-certified-checkpoint-sync-at-start-up-a-node-whose-finalized.md), [D-152](D-152-epoch-change-proof-at-boundary-heights-the-state-claim-also.md).

## Options considered

Not recorded when decided.

## Decision

Epoch proofs in checkpoint sync (E6.4; refines D-130, D-152): from version 2 a `SnapshotRequest` names the epoch the asker holds and the offer carries one `EpochLink` (the boundary state certificate and the next set) per epoch from it to the checkpoint's, at most 1,024; the asker checks them in order from its own set, verifies the checkpoint and its range under the checkpoint epoch's set, and records the epochs with the new base in one transaction; a checkpoint at a boundary leaves the node at the start of the next epoch, rooted at the closing block; a different proof for an epoch already held is refused (`ConflictingEpoch`); each store keeps every boundary certificate as its epoch's proof and never prunes them

## Consequences

One exchange gives a node far behind both the state and the sets to verify it with; refusing a second proof for a held epoch is the defence against keys of a past set (fault assumption across epochs).

## Confirmation

Checked by:

- `node/tests/followers::a_checkpoint_in_a_later_epoch_is_proven_from_genesis`
- `storage/tests/epochs::epoch_proofs_are_kept_and_a_conflicting_one_is_refused`
- `node::checkpoint_sync::tests::an_offer_in_a_later_epoch_is_proven_link_by_link`
