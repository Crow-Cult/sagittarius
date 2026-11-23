---
id: D-40
title: A block enters the tree only as a proposal signed by leader(round)
status: accepted
date: 2026-11-03
deciders: [maintainer]
area: consensus
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - consensus/tests/tree::proposals_on_known_parents_are_validated_stored_and_reported
  - consensus/tests/tree::invalid_proposals_change_nothing
  - types::message::tests::proposal_signature_checks_without_the_parent
---

# D-40: A block enters the tree only as a proposal signed by leader(round)

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-03, from E2.3, the block tree. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

A block enters the tree only as a proposal signed by `leader(round)` (checked first, before the parent is needed, through `SignedProposal`) or as a fetched block whose ID is wanted. An ID is wanted only when a verified QC, or a buffered child's verified `justify` for that exact parent, vouches for it. At most one unrequested block per round is kept

## Consequences

Unsigned data can neither fill memory nor trigger fetches; an equivocating leader costs one slot per round, and the certified block still arrives as a wanted fetch.

## Confirmation

Checked by:

- `consensus/tests/tree::proposals_on_known_parents_are_validated_stored_and_reported`
- `consensus/tests/tree::invalid_proposals_change_nothing`
- `types::message::tests::proposal_signature_checks_without_the_parent`
