---
id: D-103
title: Activity: a validator is active after a block at height H if it signed the justify QC of
status: accepted
date: 2026-11-05
deciders: [maintainer]
area: consensus
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - consensus::reputation::tests::activity_records_each_certificate_signer_at_its_height_and_never_falls
  - consensus::reputation::tests::activity_window_and_risk
---

# D-103: Activity: a validator is active after a block at height H if it signed the justify QC of

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-05, from E4.8, leader reputation. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Activity: a validator is active after a block at height `H` if it signed the `justify` QC of one of the last `W = 10` blocks of that block's chain (genesis counts everyone active for the first `W` heights). Leaders put every vote they collected into the QC they propose on, not only the first quorum, and wait up to Δ for the votes of validators that voted the previous time they formed a QC and would otherwise not be active after the new block

## Consequences

Activity is part of the chain, not of any node's view. The wait costs time only for a slow but live validator at the edge of the window (about once per `W` blocks); a crashed one did not vote at the previous collection, so nobody waits for it. A restarted node rebuilds its root's activity from its last `W` finalized blocks.

## Confirmation

Checked by:

- `consensus::reputation::tests::activity_records_each_certificate_signer_at_its_height_and_never_falls`
- `consensus::reputation::tests::activity_window_and_risk`
