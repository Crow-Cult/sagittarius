---
id: D-48
title: Simulator layout: sagittarius-sim's scheduler, network, faults, trace
status: accepted
date: 2026-11-03
deciders: [maintainer]
area: simulator
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - sim/tests/core::messages_arrive_in_time_order_and_cancelled_timers_never_fire
  - sim/tests/consensus::a_healthy_cluster_commits_and_replays_exactly
---

# D-48: Simulator layout: sagittarius-sim's scheduler, network, faults, trace

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-03, from M3, the simulator. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Only what the log's own text states:

- Simulator layout: `sagittarius-sim`'s scheduler, network, faults, trace, and assertions are generic over a small `SimNode` trait that depends only on `types` (honoring "M1 only");

## Decision

Simulator layout: `sagittarius-sim`'s scheduler, network, faults, trace, and assertions are generic over a small `SimNode` trait that depends only on `types` (honoring "M1 only"); a `scenarios` module, behind a dependency on `consensus` and `execution`, implements it for the real reducer

## Consequences

The generic core is reusable for M4 nodes and the M5 executor; only the adapter knows the reducer's API.

## Confirmation

Checked by:

- `sim/tests/core::messages_arrive_in_time_order_and_cancelled_timers_never_fire`
- `sim/tests/consensus::a_healthy_cluster_commits_and_replays_exactly`
