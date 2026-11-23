---
id: D-45
title: The next leader collects votes only for views from the current one to current + 2
status: accepted
date: 2026-11-03
deciders: [maintainer]
area: consensus
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - consensus::votes::tests::a_voter_counts_once_per_view_even_for_another_block
  - consensus::votes::tests::quorum_is_power_per_block_reached_exactly_at_the_threshold
  - consensus/tests/reducer::votes_beyond_the_window_are_not_kept
---

# D-45: The next leader collects votes only for views from the current one to current + 2

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-03, from E2.4, the reducer. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

The next leader collects votes only for views from the current one to `current + 2`, counts one vote per voter per view, and forms the QC once per view with `CertVerifier::assemble_qc` (no second verification)

## Consequences

Vote memory is bounded by three views of the validator set; a slightly lagging leader still forms the QC.

## Confirmation

Checked by:

- `consensus::votes::tests::a_voter_counts_once_per_view_even_for_another_block`
- `consensus::votes::tests::quorum_is_power_per_block_reached_exactly_at_the_threshold`
- `consensus/tests/reducer::votes_beyond_the_window_are_not_kept`
