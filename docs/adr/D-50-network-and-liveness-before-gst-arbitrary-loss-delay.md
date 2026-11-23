---
id: D-50
title: Network and liveness: before GST, arbitrary loss, delay, duplication, reordering
status: accepted
date: 2026-11-03
deciders: [maintainer]
area: simulator
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - sim/tests/core::a_partition_blocks_traffic_until_it_heals_and_then_delta_holds
  - sim/tests/mocks::a_split_without_quorum_stalls_and_progress_resumes_after_gst
  - sim/tests/catalog::a_missed_liveness_bound_is_reported
---

# D-50: Network and liveness: before GST, arbitrary loss, delay, duplication, reordering

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-03, from M3, the simulator. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Only what the log's own text states:

- Every honest node must commit a new block within a bound derived from the protocol's liveness argument: timer convergence plus `K` view durations, with `K` sized so that the chance of no three consecutive honest leaders in `K` views is below 10⁻⁹ for the scenario's stake The liveness test checks the protocol's argument rather than an arbitrary deadline;

## Decision

Network and liveness: before GST, arbitrary loss, delay, duplication, reordering, and partitions; after GST, delay uniform in `[1, δ]` with `δ ≤ Δ` and no loss. Every honest node must commit a new block within a bound derived from the protocol's liveness argument: timer convergence plus `K` view durations, with `K` sized so that the chance of no three consecutive honest leaders in `K` views is below 10⁻⁹ for the scenario's stake

## Consequences

The liveness test checks the protocol's argument rather than an arbitrary deadline; each scenario reports its bound and the measured time.

## Confirmation

Checked by:

- `sim/tests/core::a_partition_blocks_traffic_until_it_heals_and_then_delta_holds`
- `sim/tests/mocks::a_split_without_quorum_stalls_and_progress_resumes_after_gst`
- `sim/tests/catalog::a_missed_liveness_bound_is_reported`
