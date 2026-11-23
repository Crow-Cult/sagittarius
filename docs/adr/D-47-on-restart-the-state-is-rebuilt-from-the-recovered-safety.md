---
id: D-47
title: On restart the state is rebuilt from the recovered safety journal and the finality tip
status: accepted
date: 2026-11-03
deciders: [maintainer]
area: consensus
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - consensus/tests/reducer::a_crash_at_every_signing_boundary_stays_safe_and_recovers
  - consensus/tests/reducer::a_node_restarted_at_its_finalized_tip_does_not_finalize_it_again
  - pacemaker/tests/timers::restart_enters_the_view_after_the_recovered_high_qc
---

# D-47: On restart the state is rebuilt from the recovered safety journal and the finality tip

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-03, from E2.4, the reducer. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Only what the log's own text states:

- a resumed proposal is dropped because its block is not retained A crash at any signing boundary loses at most one proposal (liveness);

## Decision

On restart the state is rebuilt from the recovered safety journal and the finality tip (the tree is rooted at the committed tip); the locked QC seeds `high_qc` and its block is fetched; a resumed vote or timeout signature is released; a resumed proposal is dropped because its block is not retained

## Consequences

A crash at any signing boundary loses at most one proposal (liveness); votes and timeouts are not lost.

## Confirmation

Checked by:

- `consensus/tests/reducer::a_crash_at_every_signing_boundary_stays_safe_and_recovers`
- `consensus/tests/reducer::a_node_restarted_at_its_finalized_tip_does_not_finalize_it_again`
- `pacemaker/tests/timers::restart_enters_the_view_after_the_recovered_high_qc`
