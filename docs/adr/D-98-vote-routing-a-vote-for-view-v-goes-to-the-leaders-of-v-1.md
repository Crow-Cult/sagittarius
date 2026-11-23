---
id: D-98
title: Vote routing: a vote for view v goes to the leaders of v + 1 and v + 2
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: consensus
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - consensus/tests/reducer::a_silent_validator_costs_view_changes_but_not_progress
  - consensus/tests/reducer::a_healthy_network_commits_one_chain_without_view_changes
---

# D-98: Vote routing: a vote for view v goes to the leaders of v + 1 and v + 2

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E4.7, the fixes for the baseline misses. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Vote routing (refines V2 and Q1): a vote for view `v` goes to the leaders of `v + 1` and `v + 2` (once if they are the same validator), and either may assemble QC(`v`); the leader of `v + 2` accepts votes for views up to two below its current view. When the leader of `v + 1` is down, the leader of `v + 2` holds QC(`v`) when it enters by timeout certificate and extends it

## Consequences

A crashed leader costs its own view only, not the one before it as well, and the backoff exponent stays small; a QC is valid wherever it forms, so safety is unaffected. About twice the vote messages.

## Confirmation

Checked by:

- `consensus/tests/reducer::a_silent_validator_costs_view_changes_but_not_progress`
- `consensus/tests/reducer::a_healthy_network_commits_one_chain_without_view_changes`
