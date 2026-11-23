---
id: D-152
title: Epoch-change proof: at boundary heights the state claim also names the next set's hash
status: accepted
date: 2026-11-13
deciders: [maintainer]
area: protocol
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - testkit/tests/versions::boundary_state_claims_carry_the_next_set_hash
  - node::checkpoint_sync::tests::an_offer_in_a_later_epoch_is_proven_link_by_link
---

# D-152: Epoch-change proof: at boundary heights the state claim also names the next set's hash

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-13, from E6.1, epochs. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Epoch-change proof (E6.1): at boundary heights the state claim also names the next set's hash; the boundary state certificate plus the set is the proof that sync chains from genesis

## Consequences

A quorum of the outgoing set signs it after executing the closing block, so it proves both the closing block and the next set without single-entry state proofs (D-136).

## Confirmation

Checked by:

- `testkit/tests/versions::boundary_state_claims_carry_the_next_set_hash`
- `node::checkpoint_sync::tests::an_offer_in_a_later_epoch_is_proven_link_by_link`
