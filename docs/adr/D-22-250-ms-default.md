---
id: D-22
title: Δ = 250 ms default
status: accepted
date: 2026-10-31
deciders: [maintainer]
area: pacemaker
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - pacemaker::timer::tests::leader_wait_is_the_larger_of_two_delta_and_a_third_of_the_timer
  - pacemaker/tests/view_change::leader_entering_by_tc_waits_max_of_two_delta_and_a_third_of_the_timer
  - pacemaker/tests/view_change::new_view_raising_high_qc_moves_the_deadline_earlier
  - types::params::tests::timing_boundaries
---

# D-22: Δ = 250 ms default

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-10-31, from M0 and M1. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

`Δ` = 250 ms default; genesis requires `base >= 4Δ`; leader wait `max(2Δ, timer/3)`, recomputed as the leader's `high_qc` rises

## Consequences

Progress is guaranteed when real delay is at most `Δ`, and recovers from benign delays up to `cap / 6` (5 s). See [protocol](protocol.md#liveness-argument).

## Confirmation

Checked by:

- `pacemaker::timer::tests::leader_wait_is_the_larger_of_two_delta_and_a_third_of_the_timer`
- `pacemaker/tests/view_change::leader_entering_by_tc_waits_max_of_two_delta_and_a_third_of_the_timer`
- `pacemaker/tests/view_change::new_view_raising_high_qc_moves_the_deadline_earlier`
- `types::params::tests::timing_boundaries`
