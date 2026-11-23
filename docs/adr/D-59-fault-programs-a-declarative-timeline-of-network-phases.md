---
id: D-59
title: Fault programs: a declarative timeline of network phases
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: simulator
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - sim::network::tests::phases_round_trip_through_text
  - sim::network::tests::routes_follow_the_active_phase
  - sim/tests/mocks::fault_timelines_replay_exactly
---

# D-59: Fault programs: a declarative timeline of network phases

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E3.1 to E3.4. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Fault programs: a declarative timeline of network phases (`from..to` with partition groups, loss, duplication, and delay range), stored as fixture lines; GST is the start of the final, loss-free phase with delay in `[1, δ]`

## Consequences

Fault programs replay from fixtures, read clearly in reports, and E3.5 can shrink them by dropping or shortening phases.

## Confirmation

Checked by:

- `sim::network::tests::phases_round_trip_through_text`
- `sim::network::tests::routes_follow_the_active_phase`
- `sim/tests/mocks::fault_timelines_replay_exactly`
