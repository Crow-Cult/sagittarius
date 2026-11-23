---
id: D-150
title: Fixed-length epochs: genesis sets epoch_length
status: accepted
date: 2026-11-13
deciders: [maintainer]
area: protocol
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - testkit/tests/epochs::epochs_follow_the_height_and_roll_without_a_change
  - config::genesis::tests::a_version_2_genesis_carries_the_epoch_length
---

# D-150: Fixed-length epochs: genesis sets epoch_length

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-13, from E6.1, epochs. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Fixed-length epochs (E6.1): genesis sets `epoch_length` (a multiple of 1,000, default 10,000; tests 1,000); epoch e covers heights e·L + 1 to (e + 1)·L; every boundary runs the handoff, even with an unchanged set

## Consequences

The handoff path runs constantly, not only on rare changes, and epoch proofs sit at heights known in advance, which are certified (D-128) and checkpoint heights (D-100).

## Confirmation

Checked by:

- `testkit/tests/epochs::epochs_follow_the_height_and_roll_without_a_change`
- `config::genesis::tests::a_version_2_genesis_carries_the_epoch_length`
