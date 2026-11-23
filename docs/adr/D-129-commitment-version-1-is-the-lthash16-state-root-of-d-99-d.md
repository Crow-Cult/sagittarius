---
id: D-129
title: Commitment version 1 is the LtHash16 state root of D-99/D-124
status: accepted
date: 2026-11-07
deciders: [maintainer]
area: execution
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - tools/vectors/gen.py
  - execution/tests/executor::the_root_commits_to_height_block_and_the_multiset_of_entries_and_nonces
---

# D-129: Commitment version 1 is the LtHash16 state root of D-99/D-124

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-07, from E5.4, state certificates. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Commitment version 1 is the LtHash16 state root of D-99/D-124 (`height ‖ block_id ‖ accumulator`). The statement carries the version, so a Merkle commitment for single-entry proofs can be added as version 2 without invalidating issued certificates

## Consequences

Enough to verify whole snapshots now; per-balance proofs need a different structure and a later decision.

## Confirmation

Checked by:

- `tools/vectors/gen.py`
- `execution/tests/executor::the_root_commits_to_height_block_and_the_multiset_of_entries_and_nonces`
