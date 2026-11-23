---
id: D-165
title: One reducer per epoch: CertVerifier, BlockValidator and Engine own their epoch's set
status: accepted
date: 2026-11-14
deciders: [maintainer]
area: consensus
kind: code
refines: [D-151]
supersedes: []
superseded_by: []
enforced_by:
  - testkit/tests/handoff::epoch_start_verifies_only_at_its_own_epochs_root
  - sim/tests/epochs::each_epoch_starts_on_the_closing_block_and_suffix_blocks_stay_out
  - node/tests/epochs::four_nodes_cross_an_epoch_boundary_and_restart_inside_the_next
---

# D-165: One reducer per epoch: CertVerifier, BlockValidator and Engine own their epoch's set

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-14, from E6.4, the handoff. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-151](D-151-boundary-rules-b1-blocks-above-the-boundary-carry-empty.md).

## Options considered

Only what the log's own text states:

- messages name their epoch: earlier epochs' are dropped, the next epoch's are buffered (at most 1,024) until the handoff;
- a validator outside the next set stops consensus (retires) Each epoch's rules see exactly one set, so a certificate cannot be checked against the wrong one, and the handoff is a runtime step between two pure reducers rather than a mode inside one.

## Decision

One reducer per epoch (E6.4; refines D-151 B3): `CertVerifier`, `BlockValidator` and `Engine` own their epoch's set (`ValidatorSet` shares its validators behind an `Arc`), verifier and hasher; when the closing block is final and executed, the reducer emits `EpochClosed`, the runtime records the handoff in the block store (an `EPOCHS` table: the closed epoch's record with its closing block, the next one's record with the set execution chose) and builds the next epoch's engine and reducer state rooted at the closing block at view 0, with fresh pacemaker, reputation window, vote buffers and timers; messages name their epoch: earlier epochs' are dropped, the next epoch's are buffered (at most 1,024) until the handoff; a validator outside the next set stops consensus (retires)

## Consequences

Each epoch's rules see exactly one set, so a certificate cannot be checked against the wrong one, and the handoff is a runtime step between two pure reducers rather than a mode inside one.

## Confirmation

Checked by:

- `testkit/tests/handoff::epoch_start_verifies_only_at_its_own_epochs_root`
- `sim/tests/epochs::each_epoch_starts_on_the_closing_block_and_suffix_blocks_stay_out`
- `node/tests/epochs::four_nodes_cross_an_epoch_boundary_and_restart_inside_the_next`
