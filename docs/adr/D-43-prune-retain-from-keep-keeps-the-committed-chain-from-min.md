---
id: D-43
title: prune(retain_from, keep) keeps the committed chain from min
status: accepted
date: 2026-11-03
deciders: [maintainer]
area: consensus
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - consensus/tests/tree::pruning_keeps_the_committed_chain_its_descendants_and_kept_blocks
---

# D-43: prune(retain_from, keep) keeps the committed chain from min

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-03, from E2.3, the block tree. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Only what the log's own text states:

- everything else, and orphans and wants at or below the committed tip, is dropped.

## Decision

`prune(retain_from, keep)` keeps the committed chain from `min(retain_from, committed height, height of any kept committed block)` up to the tip, plus every descendant of the tip; everything else, and orphans and wants at or below the committed tip, is dropped. The oldest kept committed block becomes the root; `high_qc` is kept as a certificate

## Consequences

The locked and `high_qc` blocks survive when passed in `keep`; forks of committed history are freed. Serving older committed blocks is the block store's job (M4).

## Confirmation

Checked by:

- `consensus/tests/tree::pruning_keeps_the_committed_chain_its_descendants_and_kept_blocks`
