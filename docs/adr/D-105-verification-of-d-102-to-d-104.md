---
id: D-105
title: Verification of D-102 to D-104
status: accepted
date: 2026-11-05
deciders: [maintainer]
area: simulator
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - sim::scenarios::liveness::tests::the_bound_scales_with_the_timer_cap
  - sim/tests/catalog::the_scenario_matrix_passes_and_renders_the_report
---

# D-105: Verification of D-102 to D-104

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-05, from E4.8, leader reputation. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Only what the log's own text states:

- simulator scenarios `crashed-validator` (asserted at no less than half the healthy finality rate, D-101), `slow-validator` (a low-stake honest validator 12 ms slower than the rest keeps at least 75% of its D-13 views) and `dropped-votes` (as before, with a Byzantine validator that removes its vote from the QCs it proposes on);

## Decision

Verification of D-102 to D-104: the D-70 bound becomes `(1 + W + K) · (cap + 2Δ)` (W views for activity to converge after GST); Python golden vectors for the sample among a subset; simulator scenarios `crashed-validator` (asserted at no less than half the healthy finality rate, D-101), `slow-validator` (a low-stake honest validator 12 ms slower than the rest keeps at least 75% of its D-13 views) and `dropped-votes` (as before, with a Byzantine validator that removes its vote from the QCs it proposes on); re-pinned traces, regenerated M3 report, baseline rerun

## Consequences

A deterministic regression test for each side effect named before the decision: crashed-leader progress, the slowest honest node, and a Byzantine QC builder.

## Confirmation

Checked by:

- `sim::scenarios::liveness::tests::the_bound_scales_with_the_timer_cap`
- `sim/tests/catalog::the_scenario_matrix_passes_and_renders_the_report`
