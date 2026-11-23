---
id: D-73
title: Minimizer: greedy one-step shrinking of the fixture text
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: simulator
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - sim::minimize::tests::shrinks_to_the_fault_that_matters
  - sim::minimize::tests::halving_keeps_ranges_non_empty
  - sim/tests/catalog::beyond_the_bound_forks_and_minimizes
---

# D-73: Minimizer: greedy one-step shrinking of the fixture text

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E3.5. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Minimizer: greedy one-step shrinking of the fixture text (drop a fault, then a program or phase word, then halve phases and crashes, then halve the target height) while a caller-supplied predicate still sees the same failure

## Consequences

Saved counterexamples are small and readable; schedule-level shrinking is not needed while runs are seed-determined.

## Confirmation

Checked by:

- `sim::minimize::tests::shrinks_to_the_fault_that_matters`
- `sim::minimize::tests::halving_keeps_ranges_non_empty`
- `sim/tests/catalog::beyond_the_bound_forks_and_minimizes`
