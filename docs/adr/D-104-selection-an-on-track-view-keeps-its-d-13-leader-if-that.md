---
id: D-104
title: Selection: an on-track view keeps its D-13 leader if that validator is active
status: accepted
date: 2026-11-05
deciders: [maintainer]
area: consensus
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - consensus::reputation::tests::on_track_leaders_follow_the_d104_rule_in_every_branch
  - consensus::reputation::tests::a_backup_is_never_the_d13_leader_unless_it_is_alone
  - consensus/tests/reducer::a_silent_validator_is_replaced_once_the_window_passes
---

# D-104: Selection: an on-track view keeps its D-13 leader if that validator is active

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-05, from E4.8, leader reputation. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Selection (refines the selected option "weighted hash, skip last"): an on-track view keeps its D-13 leader if that validator is active; otherwise the leader is the D-13 stake-weighted sample (same digest) among the active validators, leaving out the parent block's proposer unless no one else is active

## Consequences

Active validators keep exactly their D-13 views, so stake proportionality and predictability are unchanged and only views of inactive validators change hands; that also keeps the per-view honest-leader probability of the D-70 argument at `p` or better.

## Confirmation

Checked by:

- `consensus::reputation::tests::on_track_leaders_follow_the_d104_rule_in_every_branch`
- `consensus::reputation::tests::a_backup_is_never_the_d13_leader_unless_it_is_alone`
- `consensus/tests/reducer::a_silent_validator_is_replaced_once_the_window_passes`
