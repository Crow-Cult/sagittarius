---
id: D-72
title: The M3 acceptance set is scenarios::catalog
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
---

# D-72: The M3 acceptance set is scenarios::catalog

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E3.5. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

The M3 acceptance set is `scenarios::catalog`: 19 fixtures with short timers (Δ 20 ms, cap 2 s) and clients sending every transaction kind. They cover 4 equal with 1 faulty, 7 with 2 faulty, unequal stake, and a beyond-the-bound experiment that is expected to fork. The default timing stays covered by the regression fixtures

## Consequences

The whole matrix runs in seconds on every CI run, and each entry maps to a required scenario.

## Confirmation

Checked by:

- `sim/tests/catalog::the_scenario_matrix_passes_and_renders_the_report`
