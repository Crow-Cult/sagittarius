---
id: D-172
title: Followers: a node whose key is not in the current set runs without a reducer: it pulls
status: accepted
date: 2026-11-22
deciders: [maintainer]
area: node
kind: code
refines: [D-153, D-169]
supersedes: []
superseded_by: []
enforced_by:
  - node/tests/followers::a_key_outside_the_set_follows_and_signs_nothing
  - consensus/tests/committed::a_range_is_final_up_to_the_childs_parent
  - node/tests/followers::a_set_change_swaps_a_validator_and_a_follower_at_the_boundary
---

# D-172: Followers: a node whose key is not in the current set runs without a reducer: it pulls

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-22, from E6.4, membership, checkpoints and followers. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-153](D-153-followers-a-node-not-in-the-current-set-runs-as-a-non.md), [D-169](D-169-catching-up-to-a-closed-epoch-a-reducer-that-receives-any.md).

## Options considered

Not recorded when decided.

## Decision

Followers (E6.4; D-153): a node whose key is not in the current set runs without a reducer: it pulls committed ranges one at a time from its finalized tip, from any connected peer, checks each without a block tree (anchored by the last block's QC, C1 on its parent, nothing above the boundary final, `verify_committed`), stores, executes and begins each next epoch itself, polling again at once after progress and every 4Δ otherwise; it signs nothing and answers committed-range requests from its store; at a boundary whose set holds its key it starts validating on the closing block, and a validator outside the next set follows from there; a node that hears an earlier epoch's message from a member of that epoch answers it, within its budget, with a message of its own epoch, so a validator that left and missed the closing commit range-syncs to the boundary (extends D-169); set changes are submitted as D-173 describes (E6.5)

## Consequences

Followers lag by two blocks and a poll, add nothing to validators' fan-out, and reuse range sync's format and checks; a leaving validator otherwise hears nothing of the next epoch.

## Confirmation

Checked by:

- `node/tests/followers::a_key_outside_the_set_follows_and_signs_nothing`
- `consensus/tests/committed::a_range_is_final_up_to_the_childs_parent`
- `node/tests/followers::a_set_change_swaps_a_validator_and_a_follower_at_the_boundary`
