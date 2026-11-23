---
id: D-51
title: Traces: a fixture is a scenario spec plus a seed
status: accepted
date: 2026-11-03
deciders: [maintainer]
area: simulator
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - sim::trace::tests::equal_inputs_give_equal_chains_and_any_change_is_located
  - sim/tests/core::the_same_seed_replays_the_same_trace_and_another_seed_diverges
  - sim/tests/consensus::a_changed_schedule_is_located_to_its_first_event
  - sim/tests/consensus::regression_fixtures_replay
---

# D-51: Traces: a fixture is a scenario spec plus a seed

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-03, from M3, the simulator. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Traces: a fixture is a scenario spec plus a seed. Every event extends a BLAKE3 digest chain over (time, node, input, effects), and replay compares chains to find the first divergent event. Minimized failing cases are kept as small text fixtures in `crates/sim/regressions/`

## Consequences

Fixtures are tiny and need no serialization framework; a behavior change after a code edit is pinpointed to one event. Fixtures depend on the scenario generator staying stable.

## Confirmation

Checked by:

- `sim::trace::tests::equal_inputs_give_equal_chains_and_any_change_is_located`
- `sim/tests/core::the_same_seed_replays_the_same_trace_and_another_seed_diverges`
- `sim/tests/consensus::a_changed_schedule_is_located_to_its_first_event`
- `sim/tests/consensus::regression_fixtures_replay`
