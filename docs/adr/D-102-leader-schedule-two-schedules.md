---
id: D-102
title: Leader schedule: two schedules
status: accepted
date: 2026-11-05
deciders: [maintainer]
area: consensus
kind: code
refines: [D-13, D-98]
supersedes: []
superseded_by: []
enforced_by:
  - consensus::reputation::tests::on_track_leaders_follow_the_d104_rule_in_every_branch
  - consensus/tests/reducer::a_backup_proposes_when_the_d13_leader_of_a_tc_view_is_down
  - crypto::leader::tests::leader_among_everyone_is_the_d13_leader_and_respects_the_mask
---

# D-102: Leader schedule: two schedules

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-05, from E4.8, leader reputation. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-13](D-13-leader-election-stake-weighted-sampling-from-a-hash-of.md), [D-98](D-98-vote-routing-a-vote-for-view-v-goes-to-the-leaders-of-v-1.md).

## Options considered

Not recorded when decided.

## Decision

Leader schedule (refines D-13, D-98): two schedules. A proposal without a timeout certificate is on track: it extends `QC_{v-1}`, and its leader is the on-track leader computed from the chain ending at the certified block `B_{v-1}`, so every node holding that QC agrees. A proposal carrying `TC_{v-1}` is led by the D-13 leader, which now attaches the TC whenever it entered by one, even on `QC_{v-1}`; a backup (the D-13 sample among everyone but that leader) may also propose with the TC, 2Δ after its own leader wait, unless it has seen a valid proposal for the view by then. Votes for `v` go to the on-track leader of `v + 1` (after the voted block), the D-13 leader of `v + 2`, and the block's proposer; the latter two relay the QC after Δ if the view has not moved on. Votes that arrive before their block are kept until it does

## Consequences

Agreement comes from the chain, without an extra round; after a timeout nodes may disagree on the highest QC but not on the view, so they fall back to D-13. Found while implementing (a mid-run crash on the node stalled for 20 s): before the activity window passes, D-13 runs of the down validator in timeout views and honest views whose next two leaders were down failed in a row with growing timers; the backup and the proposer as collector remove both. After GST the D-13 leader's proposal reaches every node before the backup's, so it is the one voted for. Safety is unchanged (one vote per view).

## Confirmation

Checked by:

- `consensus::reputation::tests::on_track_leaders_follow_the_d104_rule_in_every_branch`
- `consensus/tests/reducer::a_backup_proposes_when_the_d13_leader_of_a_tc_view_is_down`
- `crypto::leader::tests::leader_among_everyone_is_the_d13_leader_and_respects_the_mask`
