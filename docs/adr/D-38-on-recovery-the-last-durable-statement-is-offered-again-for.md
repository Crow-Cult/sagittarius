---
id: D-38
title: On recovery the last durable statement is offered again for signing (resume)
status: accepted
date: 2026-11-03
deciders: [maintainer]
area: safety
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - safety/tests/recovery::every_boundary_of_a_vote_survives_a_crash_without_conflict
  - safety/tests/recovery::every_boundary_of_a_proposal_survives_a_crash_without_equivocation
  - safety/tests/recovery::a_crash_between_stacked_intents_keeps_every_durable_update
---

# D-38: On recovery the last durable statement is offered again for signing (resume)

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-03, from E2.2, the safety journal. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

On recovery the last durable statement is offered again for signing (`resume`); intent IDs continue from the last durable sequence

## Consequences

A crash between persisting and sending loses no vote, and the retry signs the same bytes. Earlier stacked statements are not re-offered: losing them costs liveness only.

## Confirmation

Checked by:

- `safety/tests/recovery::every_boundary_of_a_vote_survives_a_crash_without_conflict`
- `safety/tests/recovery::every_boundary_of_a_proposal_survives_a_crash_without_equivocation`
- `safety/tests/recovery::a_crash_between_stacked_intents_keeps_every_durable_update`
