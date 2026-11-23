---
id: D-101
title: Verification of D-98: recompute the D-70 liveness bound, add a simulator scenario with one
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: simulator
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - sim/tests/catalog::the_scenario_matrix_passes_and_renders_the_report
  - sim::scenarios::liveness::tests::the_bound_scales_with_the_timer_cap
---

# D-101: Verification of D-98: recompute the D-70 liveness bound, add a simulator scenario with one

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E4.7, the fixes for the baseline misses. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Verification of D-98: recompute the D-70 liveness bound, add a simulator scenario with one crashed validator that asserts the finality rate stays at least half the healthy rate, regenerate the M3 report and re-pin the saved fault traces (they change by design, with every assertion still passing), then rerun the node baseline against every D-96 target

## Consequences

A deterministic regression test for crashed-leader progress, and the M3 evidence kept current.

## Confirmation

Checked by:

- `sim/tests/catalog::the_scenario_matrix_passes_and_renders_the_report`
- `sim::scenarios::liveness::tests::the_bound_scales_with_the_timer_cap`
