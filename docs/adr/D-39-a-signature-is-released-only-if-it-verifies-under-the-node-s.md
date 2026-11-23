---
id: D-39
title: A signature is released only if it verifies under the node's key for the durable statement
status: accepted
date: 2026-11-03
deciders: [maintainer]
area: safety
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - safety/tests/intents::signatures_that_do_not_match_the_durable_statement_are_rejected
  - safety/tests/intents::halt_withholds_signatures_already_in_flight
---

# D-39: A signature is released only if it verifies under the node's key for the durable statement

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-03, from E2.2, the safety journal. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

A signature is released only if it verifies under the node's key for the durable statement. A halt withholds every signature still in flight. `HaltEvidence` can be built only from a real conflict (two QCs of one view for different blocks, or a commit at a height already finalized with another block), and a vote whose justify conflicts with the lock in the same view returns that evidence

## Consequences

A faulty or misrouted signer cannot get a wrong signature sent. Evidence is never a duplicate delivery.

## Confirmation

Checked by:

- `safety/tests/intents::signatures_that_do_not_match_the_durable_statement_are_rejected`
- `safety/tests/intents::halt_withholds_signatures_already_in_flight`
