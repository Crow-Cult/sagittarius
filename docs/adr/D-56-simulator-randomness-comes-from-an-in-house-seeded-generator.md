---
id: D-56
title: Simulator randomness comes from an in-house seeded generator
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: simulator
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - sim::rng::tests::matches_the_reference_implementation
  - sim::rng::tests::forks_are_independent_and_reproducible
---

# D-56: Simulator randomness comes from an in-house seeded generator

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E3.1 to E3.4. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Simulator randomness comes from an in-house seeded generator (SplitMix64 seeding xoshiro256\*\*), not an external RNG crate

## Consequences

A seed replays the same schedule on every platform and toolchain, and the sim adds no dependency whose stream could change on upgrade.

## Confirmation

Checked by:

- `sim::rng::tests::matches_the_reference_implementation`
- `sim::rng::tests::forks_are_independent_and_reproducible`
