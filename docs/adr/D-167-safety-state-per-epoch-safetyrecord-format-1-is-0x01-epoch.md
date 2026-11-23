---
id: D-167
title: Safety state per epoch: SafetyRecord format 1 is 0x01 ‖ epoch u64 ‖ the format 0 fields
status: accepted
date: 2026-11-14
deciders: [maintainer]
area: safety
kind: code
refines: [D-35]
supersedes: []
superseded_by: []
enforced_by:
  - safety/tests/epochs::each_epoch_starts_fresh_at_its_root_after_the_last_sequence
  - safety/tests/epochs::a_halt_carries_over_into_later_epochs
  - safety/tests/epochs::records_written_before_epochs_are_epoch_0
---

# D-167: Safety state per epoch: SafetyRecord format 1 is 0x01 ‖ epoch u64 ‖ the format 0 fields

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-14, from E6.4, the handoff. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-35](D-35-the-timeout-buffer-keeps-every-current-view-timeout-plus.md).

## Options considered

Not recorded when decided.

## Decision

Safety state per epoch (E6.4; refines D-35): `SafetyRecord` format 1 is `0x01 ‖ epoch u64 ‖` the format 0 fields; format 0 records read as epoch 0; recovery for epoch e starts at e's root with nothing voted, takes only epoch e's records, checks journal sequences across all records, and refuses a record of a later epoch (`FutureEpoch`) or a halt recorded in an earlier epoch with no record since (`HaltedInEarlierEpoch`)

## Consequences

Views restart at each epoch, so an earlier epoch's last vote must not block the new one, while a journal ahead of the store, or a halt, still stops the node.

## Confirmation

Checked by:

- `safety/tests/epochs::each_epoch_starts_fresh_at_its_root_after_the_last_sequence`
- `safety/tests/epochs::a_halt_carries_over_into_later_epochs`
- `safety/tests/epochs::records_written_before_epochs_are_epoch_0`
