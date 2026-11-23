---
id: D-84
title: Fetch routing: a fetch goes to a connected peer chosen by its fetch ID
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: node
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - node::fetch::tests::retries_rotate_and_only_the_asked_peer_answers_in_time
  - node/tests/sync::sync_answers_from_peers_not_asked_are_dropped
---

# D-84: Fetch routing: a fetch goes to a connected peer chosen by its fetch ID

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E4.3, sync and recovery. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Fetch routing: a fetch goes to a connected peer chosen by its fetch ID (a retry has a new ID, so it asks another peer); only a `SyncResponse` from the asked peer, with the fetch's request ID, reaches the reducer; `FetchFailed` after 4Δ (D-68), also when no peer was connected to ask, so retries are paced

## Consequences

A peer cannot inject answers to fetches it was not asked; a silent or absent peer costs one deadline.

## Confirmation

Checked by:

- `node::fetch::tests::retries_rotate_and_only_the_asked_peer_answers_in_time`
- `node/tests/sync::sync_answers_from_peers_not_asked_are_dropped`
