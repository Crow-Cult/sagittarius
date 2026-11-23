---
id: D-53
title: Workload: seeded clients sign toy transactions
status: accepted
date: 2026-11-03
deciders: [maintainer]
area: simulator
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - sim/tests/mocks::client_kinds_follow_the_configured_shares
  - sim/tests/mocks::clients_drive_every_receipt_kind_and_roots_agree
---

# D-53: Workload: seeded clients sign toy transactions

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-03, from M3, the simulator. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Workload: seeded clients sign toy transactions (mostly valid, plus a share of stale, gapped, and invalid ones) and submit them to random nodes' FIFO queues, which `RequestBatch` reaps up to the limits. Cross-node duplicates are allowed and rejected by execution

## Consequences

Exercises the D-17 receipts and duplicate handling without pulling the M4 mempool forward.

## Confirmation

Checked by:

- `sim/tests/mocks::client_kinds_follow_the_configured_shares`
- `sim/tests/mocks::clients_drive_every_receipt_kind_and_roots_agree`
