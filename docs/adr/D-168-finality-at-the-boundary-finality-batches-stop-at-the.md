---
id: D-168
title: Finality at the boundary: finality batches stop at the boundary H_e
status: accepted
date: 2026-11-14
deciders: [maintainer]
area: consensus
kind: code
refines: [D-151]
supersedes: []
superseded_by: []
enforced_by:
  - testkit/tests/handoff::a_commit_proof_bridges_the_suffix
  - consensus/tests/committed::the_suffix_is_the_bridge_and_never_final
---

# D-168: Finality at the boundary: finality batches stop at the boundary H_e

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-14, from E6.4, the handoff. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-151](D-151-boundary-rules-b1-blocks-above-the-boundary-carry-empty.md).

## Options considered

Not recorded when decided.

## Decision

Finality at the boundary (E6.4; D-151 B1): finality batches stop at the boundary H_e; a commit whose tip X lies above H_e finalizes up to H_e, and its `CommitProof` gains `bridge`, the suffix blocks from H_e's child to X, so `proves(T_e)` links T_e, the bridge, X and X's child; storage appends the bridge (a block sequence) to the proof only when it is non-empty; committed ranges stop at their epoch's boundary and a sync answer ends with the bridge, the child and its QC

## Consequences

Suffix blocks are never final, yet the proof that T_e is final must reach past them; version 0 and 1 proofs and stores keep their bytes.

## Confirmation

Checked by:

- `testkit/tests/handoff::a_commit_proof_bridges_the_suffix`
- `consensus/tests/committed::the_suffix_is_the_bridge_and_never_final`
