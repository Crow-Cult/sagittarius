---
id: D-37
title: Authorization checks a *reserved* state that includes every intent in flight
status: accepted
date: 2026-11-03
deciders: [maintainer]
area: safety
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - safety/tests/intents::reservation_blocks_conflicts_but_lets_other_intents_stack
  - safety/tests/intents::in_flight_intents_are_bounded
  - safety/tests/vote_rule::one_vote_per_view_even_before_the_first_is_durable
---

# D-37: Authorization checks a *reserved* state that includes every intent in flight

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-03, from E2.2, the safety journal. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Authorization checks a *reserved* state that includes every intent in flight, so non-conflicting intents (proposal, vote, timeout) stack while conflicting ones are refused at once; at most 8 are in flight, and a halt is always accepted. Acknowledgments must arrive in issue order with increasing sequences; anything else, or any write failure, stops signing until restart

## Consequences

Concurrent events cannot authorize two votes, and the reducer need not serialize its requests. A slow journal surfaces as `Busy`.

## Confirmation

Checked by:

- `safety/tests/intents::reservation_blocks_conflicts_but_lets_other_intents_stack`
- `safety/tests/intents::in_flight_intents_are_bounded`
- `safety/tests/vote_rule::one_vote_per_view_even_before_the_first_is_durable`
