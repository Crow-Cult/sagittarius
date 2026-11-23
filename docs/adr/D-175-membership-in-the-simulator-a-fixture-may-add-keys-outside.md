---
id: D-175
title: Membership in the simulator: a fixture may add keys outside the genesis set
status: accepted
date: 2026-11-22
deciders: [maintainer]
area: simulator
kind: code
refines: [D-170, D-172]
supersedes: []
superseded_by: []
enforced_by:
  - sim/tests/epochs::a_key_outside_the_set_follows_across_the_boundary
  - sim/tests/catalog::the_scenario_matrix_passes_and_renders_the_report
---

# D-175: Membership in the simulator: a fixture may add keys outside the genesis set

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-22, from E6.5, submission, the default and the simulator. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-170](D-170-transport-membership-any-node-whose-key-signs-its-noise-key.md), [D-172](D-172-followers-a-node-whose-key-is-not-in-the-current-set-runs.md).

## Options considered

Not recorded when decided.

## Decision

Membership in the simulator (E6.5; mirrors D-170, D-172): a fixture may add keys outside the genesis set (`followers = n`), each run by a node that follows by committed ranges with the node's checks (`verify_committed`) until a set holds its key; members are numbered genesis keys first, then the extra ones, and `set_change.E` gives every member's power (0 leaves it out); nodes broadcast to the current set only and answer a member of an earlier epoch with a `NewView` of their own; the forged-attribution oracle reads signers from the set of the QC's epoch

## Consequences

Joining, leaving and replacing a key run on the rules the binary runs, under the simulator's faults, partitions and Byzantine programs.

## Confirmation

Checked by:

- `sim/tests/epochs::a_key_outside_the_set_follows_across_the_boundary`
- `sim/tests/catalog::the_scenario_matrix_passes_and_renders_the_report`
