---
id: D-166
title: The epoch start certificate: ParentCertificate::EpochStart(e) = 0x02 ‖ e u64
status: accepted
date: 2026-11-14
deciders: [maintainer]
area: protocol
kind: code
refines: [D-151]
supersedes: []
superseded_by: []
enforced_by:
  - testkit/tests/handoff::epoch_start_has_one_encoding_and_never_names_epoch_0
  - testkit/tests/handoff::epoch_start_verifies_only_at_its_own_epochs_root
---

# D-166: The epoch start certificate: ParentCertificate::EpochStart(e) = 0x02 ‖ e u64

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-14, from E6.4, the handoff. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-151](D-151-boundary-rules-b1-blocks-above-the-boundary-carry-empty.md).

## Options considered

Not recorded when decided.

## Decision

The epoch start certificate (E6.4; refines D-151 B2): `ParentCertificate::EpochStart(e)` = `0x02 ‖ e u64`, never for epoch 0, justifies only a child of epoch e's root (the closing block of epoch e − 1) and only under epoch e's set, ranks as view 0, and carries no signatures: every validator of epoch e has finalized and executed the root, with its commit proof in its store, before it acts in e (as the genesis certificate is pinned to the genesis block)

## Consequences

One certificate kind per epoch start, the same size for every set; the closing proof is already on each node's disk (D-168), and a node that lacks it cannot be in epoch e.

## Confirmation

Checked by:

- `testkit/tests/handoff::epoch_start_has_one_encoding_and_never_names_epoch_0`
- `testkit/tests/handoff::epoch_start_verifies_only_at_its_own_epochs_root`
