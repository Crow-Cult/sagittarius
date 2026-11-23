---
id: D-33
title: The leader wait (P1a "if that time has passed") is tracked without a clock
status: accepted
date: 2026-11-02
deciders: [maintainer]
area: pacemaker
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - pacemaker::timer::tests::ladder_ends_at_the_wait_and_contains_every_shorter_wait
  - pacemaker/tests/view_change::long_backoff_lengthens_the_wait_to_a_third_of_the_timer
  - pacemaker/tests/view_change::previous_view_qc_ends_the_wait_at_once_and_drops_the_entry_tc
---

# D-33: The leader wait (P1a "if that time has passed") is tracked without a clock

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-02, from E2.1, the pacemaker. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

The leader wait (P1a "if that time has passed") is tracked without a clock: at entry by TC the leader arms one timer per distinct value of `wait(j)` for `j <= k`; the largest that has fired is its elapsed time

## Consequences

Exact deadlines with no time input to the reducer. At most 9 timers with default timing, about 110 for the widest valid range.

## Confirmation

Checked by:

- `pacemaker::timer::tests::ladder_ends_at_the_wait_and_contains_every_shorter_wait`
- `pacemaker/tests/view_change::long_backoff_lengthens_the_wait_to_a_third_of_the_timer`
- `pacemaker/tests/view_change::previous_view_qc_ends_the_wait_at_once_and_drops_the_entry_tc`
