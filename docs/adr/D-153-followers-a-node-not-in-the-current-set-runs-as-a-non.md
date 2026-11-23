---
id: D-153
title: Followers: a node not in the current set runs as a non-signing follower that syncs
status: accepted
date: 2026-11-13
deciders: [maintainer]
area: protocol
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - node/tests/followers::a_key_outside_the_set_follows_and_signs_nothing
  - sim/tests/epochs::a_key_outside_the_set_follows_across_the_boundary
---

# D-153: Followers: a node not in the current set runs as a non-signing follower that syncs

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-13, from E6.1, epochs. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Followers (E6.1): a node not in the current set runs as a non-signing follower that syncs, executes and serves reads, and validates from the first epoch whose set holds its key; leaving validators keep serving sync

## Consequences

Joining validators must hold the chain before their epoch starts. Followers are also the base for a read gateway.

## Confirmation

Checked by:

- `node/tests/followers::a_key_outside_the_set_follows_and_signs_nothing`
- `sim/tests/epochs::a_key_outside_the_set_follows_across_the_boundary`
