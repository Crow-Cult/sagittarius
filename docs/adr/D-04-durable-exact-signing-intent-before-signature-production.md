---
id: D-04
title: Durable exact signing intent before signature production
status: accepted
date: 2026-10-30
deciders: [maintainer]
area: safety
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - safety/tests/intents::a_signature_is_released_only_after_the_matching_acknowledgment
  - safety/tests/recovery::every_boundary_of_a_vote_survives_a_crash_without_conflict
  - storage/tests/crash::kills_at_every_crash_point_lose_no_vote_and_allow_no_conflict
---

# D-04: Durable exact signing intent before signature production

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-10-30, from the working scope directions. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Durable exact signing intent before signature production

## Consequences

Prevent conflicting votes across crashes and concurrent events.

## Confirmation

Checked by:

- `safety/tests/intents::a_signature_is_released_only_after_the_matching_acknowledgment`
- `safety/tests/recovery::every_boundary_of_a_vote_survives_a_crash_without_conflict`
- `storage/tests/crash::kills_at_every_crash_point_lose_no_vote_and_allow_no_conflict`
