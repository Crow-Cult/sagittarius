---
id: D-03
title: Full inline payload availability before voting
status: accepted
date: 2026-10-30
deciders: [maintainer]
area: protocol
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - types::block::tests::rejects_each_validity_rule
  - consensus/tests/tree::proposals_on_known_parents_are_validated_stored_and_reported
---

# D-03: Full inline payload availability before voting

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-10-30, from the working scope directions. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Full inline payload availability before voting

## Consequences

Avoid introducing a second availability protocol in the first release.

## Confirmation

Checked by:

- `types::block::tests::rejects_each_validity_rule`
- `consensus/tests/tree::proposals_on_known_parents_are_validated_stored_and_reported`
