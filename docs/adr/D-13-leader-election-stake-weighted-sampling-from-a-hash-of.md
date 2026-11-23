---
id: D-13
title: Leader election: stake-weighted sampling from a hash of (validator set hash, epoch, view)
status: accepted
date: 2026-10-31
deciders: [maintainer]
area: protocol
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - crypto::leader::tests::schedule_is_deterministic_and_depends_on_set_hash
  - crypto::leader::tests::frequency_tracks_voting_power
  - crypto::leader::tests::schedule_depends_on_the_epoch
  - testkit/tests/vectors::rust_matches_independent_python_vectors
---

# D-13: Leader election: stake-weighted sampling from a hash of (validator set hash, epoch, view)

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-10-31, from M0 and M1. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Leader election: stake-weighted sampling from a hash of `(validator set hash, epoch, view)`

## Consequences

Stateless and `O(log n)` per lookup; see [protocol](protocol.md#leader-election). The honest-leader bound becomes probabilistic, and leaders are predictable in advance.

## Confirmation

Checked by:

- `crypto::leader::tests::schedule_is_deterministic_and_depends_on_set_hash`
- `crypto::leader::tests::frequency_tracks_voting_power`
- `crypto::leader::tests::schedule_depends_on_the_epoch`
- `testkit/tests/vectors::rust_matches_independent_python_vectors`
