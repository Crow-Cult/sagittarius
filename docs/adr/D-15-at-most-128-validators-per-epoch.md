---
id: D-15
title: At most 128 validators per epoch
status: accepted
date: 2026-10-31
deciders: [maintainer]
area: types
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - types::validator::tests::rejects_invalid_entries
  - types::validator::tests::the_largest_set_at_the_largest_power_does_not_overflow
  - config::genesis::tests::decoding_rejects_oversized_validator_lists
  - types::bitmap::tests::rejects_bits_beyond_the_set
---

# D-15: At most 128 validators per epoch

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-10-31, from M0 and M1. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

At most 128 validators per epoch

## Consequences

Protocol constant `MAX_VALIDATORS`. Individual-signature QCs stay under about 5.5 KB of signatures.

## Confirmation

Checked by:

- `types::validator::tests::rejects_invalid_entries`
- `types::validator::tests::the_largest_set_at_the_largest_power_does_not_overflow`
- `config::genesis::tests::decoding_rejects_oversized_validator_lists`
- `types::bitmap::tests::rejects_bits_beyond_the_set`
