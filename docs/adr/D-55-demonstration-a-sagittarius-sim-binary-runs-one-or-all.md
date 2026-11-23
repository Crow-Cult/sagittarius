---
id: D-55
title: Demonstration: a sagittarius-sim binary runs one or all scenarios (--seed)
status: accepted
date: 2026-11-03
deciders: [maintainer]
area: simulator
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - sim/tests/cli::list_names_every_scenario
  - sim/tests/cli::a_run_saved_with_its_trace_replays_and_a_stale_report_is_refused
  - sim/tests/catalog::the_scenario_matrix_passes_and_renders_the_report
---

# D-55: Demonstration: a sagittarius-sim binary runs one or all scenarios (--seed)

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-03, from M3, the simulator. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Demonstration: a `sagittarius-sim` binary runs one or all scenarios (`--seed`), and writes `docs/m3-acceptance.md` with each scenario's configuration, seed, liveness bound, measured progress, commits, and result. Saved fault traces are the regression fixtures. Argument parsing uses `std` only

## Consequences

The demo is one repeatable command and the report is generated, so it cannot drift from the code.

## Confirmation

Checked by:

- `sim/tests/cli::list_names_every_scenario`
- `sim/tests/cli::a_run_saved_with_its_trace_replays_and_a_stale_report_is_refused`
- `sim/tests/catalog::the_scenario_matrix_passes_and_renders_the_report`
