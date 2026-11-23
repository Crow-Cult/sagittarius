---
id: D-71
title: Per-event checks: after every event the monitor checks the safety invariants over honest
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: simulator
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - sim/tests/catalog::beyond_the_bound_forks_and_minimizes
  - sim/tests/consensus::a_node_crashed_and_restarted_rejoins_without_violations
---

# D-71: Per-event checks: after every event the monitor checks the safety invariants over honest

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E3.5. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Only what the log's own text states:

- That uses a read-only log of the last 64 lock refusals in the reducer state Failures are pinned to the event that caused them, and the livelessness attack is visible directly instead of only as a slowdown.

## Decision

Per-event checks: after every event the monitor checks the safety invariants over honest nodes and stops at the first violation, reporting its time and event number. It also checks the leader-wait guarantee: after GST, no honest node refuses an honest leader's proposal because of its lock. That uses a read-only log of the last 64 lock refusals in the reducer state

## Consequences

Failures are pinned to the event that caused them, and the livelessness attack is visible directly instead of only as a slowdown.

## Confirmation

Checked by:

- `sim/tests/catalog::beyond_the_bound_forks_and_minimizes`
- `sim/tests/consensus::a_node_crashed_and_restarted_rejoins_without_violations`
