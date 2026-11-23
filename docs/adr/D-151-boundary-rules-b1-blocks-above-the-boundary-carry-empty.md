---
id: D-151
title: Boundary rules: B1 blocks above the boundary carry empty payloads and epoch e finalizes
status: accepted
date: 2026-11-13
deciders: [maintainer]
area: protocol
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - spec/tla/epochs.cfg
  - spec/tla/epochs_nocommit.cfg
  - spec/tla/epochs_notruncate.cfg
  - testkit/tests/handoff::an_epoch_starts_on_its_root_and_suffix_blocks_are_empty
  - sim/tests/epochs::each_epoch_starts_on_the_closing_block_and_suffix_blocks_stay_out
---

# D-151: Boundary rules: B1 blocks above the boundary carry empty payloads and epoch e finalizes

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-13, from E6.1, epochs. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Boundary rules (E6.1): B1 blocks above the boundary carry empty payloads and epoch e finalizes nothing above it; B2 epoch e + 1 starts on the finalized boundary block, justified by its commit proof, which ranks as view 0; B3 each epoch votes, locks and commits only on its own certificates, with its own safety state. Model-checked in `spec/tla/Epochs.tla` (593,235 states; starting from a certified, uncommitted block or finalizing suffix blocks both violate Safety)

## Consequences

Suffix blocks keep the handoff live when the view after the boundary fails; finality stops at the boundary, so no suffix block can conflict with the next epoch.

## Confirmation

Checked by:

- `spec/tla/epochs.cfg`
- `spec/tla/epochs_nocommit.cfg`
- `spec/tla/epochs_notruncate.cfg`
- `testkit/tests/handoff::an_epoch_starts_on_its_root_and_suffix_blocks_are_empty`
- `sim/tests/epochs::each_epoch_starts_on_the_closing_block_and_suffix_blocks_stay_out`
