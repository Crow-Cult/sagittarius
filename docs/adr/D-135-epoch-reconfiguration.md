---
id: D-135
title: Epoch reconfiguration
status: accepted
date: 2026-11-09
deciders: [maintainer]
area: protocol
kind: intent
refines: []
supersedes: [D-02]
superseded_by: []
enforced_by:
  - spec/tla/epochs.cfg
---

# D-135: Epoch reconfiguration

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-09, from the open choices. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It supersedes [D-02](D-02-fixed-genesis-membership-for-mvp.md).

## Options considered

Not recorded when decided.

## Decision

Epoch reconfiguration (resolves the "Epoch reconfiguration" open choice; ends D-02's fixed membership after the MVP): M6 is reconfiguration, before perpetuals. A validator-set change is an on-chain transaction that takes effect at an epoch boundary: the outgoing set finalizes the boundary block, and the incoming set starts the next epoch at view 0, justified by that commit. The handoff is specified and model-checked in TLA+ before it is implemented; who may submit a change and how the boundary is chosen are E6.1 decisions

## Consequences

A compromised key or a new validator otherwise needs a new chain. The handoff is safety-critical consensus work, so it goes in before more application complexity.

## Confirmation

Checked by:

- `spec/tla/epochs.cfg`
