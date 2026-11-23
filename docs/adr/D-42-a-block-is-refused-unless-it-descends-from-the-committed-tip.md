---
id: D-42
title: A block is refused unless it descends from the committed tip
status: accepted
date: 2026-11-03
deciders: [maintainer]
area: consensus
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - consensus/tests/tree::blocks_that_cannot_extend_the_committed_tip_are_refused
  - consensus/tests/traces::a_commit_that_would_replace_finalized_history_halts_the_node
---

# D-42: A block is refused unless it descends from the committed tip

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-03, from E2.3, the block tree. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

A block is refused unless it descends from the committed tip (so a parent at or below the committed height must be the tip itself), and a certified block at or below the committed round is never fetched. Two QCs for one view keep the first and report H1 evidence; the conflicting block is not fetched

## Consequences

Forks of finalized history cost nothing to ignore. Whether a certified conflicting commit halts is decided by C1 in E2.4.

## Confirmation

Checked by:

- `consensus/tests/tree::blocks_that_cannot_extend_the_committed_tip_are_refused`
- `consensus/tests/traces::a_commit_that_would_replace_finalized_history_halts_the_node`
