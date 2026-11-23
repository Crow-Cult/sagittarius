---
id: D-66
title: Serving committed ranges: the reducer answers ancestor requests from its tree and hands
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: consensus
kind: code
refines: [D-60]
supersedes: []
superseded_by: []
enforced_by:
  - consensus/tests/range_sync::committed_range_requests_go_to_storage
  - consensus::sync::tests::a_range_ends_at_a_batch_tip_followed_by_its_child
---

# D-66: Serving committed ranges: the reducer answers ancestor requests from its tree and hands

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from the D-60 design and the timeout fix. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-60](D-60-lagging-catch-up-in-m3-when-a-node-sees-certificates-beyond.md).

## Options considered

Not recorded when decided.

## Decision

Serving committed ranges (D-60): the reducer answers ancestor requests from its tree and hands every committed-range request to the runtime with `ServeCommitted { to, request }`; the runtime answers from the store. A range runs from the requested height to a batch tip with a commit proof, followed by the child block, with the child's QC in `tip_qc` (no wire change)

## Consequences

A range always ends in a proof, which the reducer's 64-block tree cannot supply for older heights; storage I/O stays in the runtime.

## Confirmation

Checked by:

- `consensus/tests/range_sync::committed_range_requests_go_to_storage`
- `consensus::sync::tests::a_range_ends_at_a_batch_tip_followed_by_its_child`
