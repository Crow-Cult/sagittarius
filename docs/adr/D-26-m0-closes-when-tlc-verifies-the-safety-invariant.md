---
id: D-26
title: M0 closes when TLC verifies the safety invariant
status: accepted
date: 2026-10-31
deciders: [maintainer]
area: process
kind: intent
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - spec/tla/equal.cfg
  - spec/tla/weighted.cfg
---

# D-26: M0 closes when TLC verifies the safety invariant

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-10-31, from M0 and M1. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

M0 closes when TLC verifies the safety invariant: 4 validators with 1 Byzantine, views up to 6, plus an unequal-weight configuration

## Consequences

Passed 2026-10-31: equal weights at 6 views, a 3-validator unequal-weight set at 6 views, and a 4-validator unequal-weight set at 5 views (6 views is out of exhaustive reach); results in [protocol](protocol.md#safety-model-check). Liveness is argued on paper and tested in the simulator, not model-checked.

## Confirmation

Checked by:

- `spec/tla/equal.cfg`
- `spec/tla/weighted.cfg`
