---
id: D-57
title: Crash model: fail-stop at durable boundaries
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: simulator
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - sim/tests/mocks::crashes_at_every_finality_boundary_keep_store_and_ledger_consistent
  - sim/tests/mocks::journal_faults_stop_signing_until_restart_and_never_double_sign
  - sim/tests/core::a_crash_drops_volatile_state_and_pending_local_events
---

# D-57: Crash model: fail-stop at durable boundaries

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E3.1 to E3.4. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Crash model: fail-stop at durable boundaries. Acknowledged journal and store writes survive a crash; in-flight ones are lost. One-shot faults strike before or after a durable write. The block store keeps the finalized chain atomically; a restart re-roots the tree at the store's finalized tip and syncs the rest. Torn and corrupt records are M4 storage work (E4.2)

## Consequences

Matches the persist-then-sign assumption; crashes land between any two runtime steps without modelling disks that lie.

## Confirmation

Checked by:

- `sim/tests/mocks::crashes_at_every_finality_boundary_keep_store_and_ledger_consistent`
- `sim/tests/mocks::journal_faults_stop_signing_until_restart_and_never_double_sign`
- `sim/tests/core::a_crash_drops_volatile_state_and_pending_local_events`
