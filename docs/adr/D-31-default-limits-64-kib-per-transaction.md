---
id: D-31
title: Default limits: 64 KiB per transaction
status: accepted
date: 2026-10-31
deciders: [maintainer]
area: types
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - types::params::tests::defaults_are_valid
  - types::params::tests::limits_reject_zero_excess_and_inconsistency
  - types::payload::tests::validation_enforces_each_limit_at_the_boundary
---

# D-31: Default limits: 64 KiB per transaction

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-10-31, from M0 and M1. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Default limits: 64 KiB per transaction; 10,000 transactions and 4 MiB of payload per block; 64 blocks per sync response

## Consequences

Genesis-bound and overridable per chain up to protocol maxima (64 MiB payload, 1,048,576 transactions, 1,024 sync blocks).

## Confirmation

Checked by:

- `types::params::tests::defaults_are_valid`
- `types::params::tests::limits_reject_zero_excess_and_inconsistency`
- `types::payload::tests::validation_enforces_each_limit_at_the_boundary`
