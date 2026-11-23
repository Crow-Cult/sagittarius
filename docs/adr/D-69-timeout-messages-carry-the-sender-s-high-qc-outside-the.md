---
id: D-69
title: Timeout messages carry the sender's high_qc outside the signature
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: consensus
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - consensus/tests/reducer::a_timeout_carrying_a_higher_qc_pulls_a_lagging_node_forward
---

# D-69: Timeout messages carry the sender's high_qc outside the signature

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from the D-60 design and the timeout fix. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Timeout messages carry the sender's `high_qc` outside the signature (`TimeoutMsg { timeout, high_qc }`); receivers run T1 on it before O2. Timeout certificates still aggregate signatures over `(context, epoch, view)` only

## Consequences

Found in E3.5: when the message carrying a QC never reaches some honest nodes, honest nodes can stay split across views forever. That happens when the message is lost before GST (D-50 allows permanent loss), and also with no loss at all when a Byzantine leader shows its proposal to one node only (the `lock-split` scenario). With the QC attached, one timeout from an advanced honest node pulls the lagging nodes forward. Wire change: the timeout message encoding and its golden vector. Safety rules are unaffected.

## Confirmation

Checked by:

- `consensus/tests/reducer::a_timeout_carrying_a_higher_qc_pulls_a_lagging_node_forward`
