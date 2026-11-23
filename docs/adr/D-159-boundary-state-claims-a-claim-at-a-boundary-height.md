---
id: D-159
title: Boundary state claims: a claim at a boundary height
status: accepted
date: 2026-11-13
deciders: [maintainer]
area: protocol
kind: code
refines: [D-152]
supersedes: []
superseded_by: []
enforced_by:
  - testkit/tests/versions::boundary_state_claims_carry_the_next_set_hash
  - config::genesis::tests::boundary_claims_name_the_unchanged_set_for_the_next_epoch
---

# D-159: Boundary state claims: a claim at a boundary height

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-13, from E6.2, version 2. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-152](D-152-epoch-change-proof-at-boundary-heights-the-state-claim-also.md).

## Options considered

Not recorded when decided.

## Decision

Boundary state claims (E6.2; refines D-152): a claim at a boundary height (a positive multiple of the epoch length, version 2) ends with `next_set_hash`, and nowhere else, so a decoder knows from the height and `Wire`; state votes and certificates decode with `Wire`; until set changes execute (E6.3) the hash is that of the genesis validators as the next epoch's set (the epoch number is part of the set hash)

## Consequences

No tag byte, one encoding per claim; nodes certify boundary heights from version 2 on with the value the handoff will use.

## Confirmation

Checked by:

- `testkit/tests/versions::boundary_state_claims_carry_the_next_set_hash`
- `config::genesis::tests::boundary_claims_name_the_unchanged_set_for_the_next_epoch`
