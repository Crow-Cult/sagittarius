---
id: D-68
title: Fetch timeouts: the runtime reports FetchFailed when an ancestor or range fetch gets no
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: consensus
kind: code
refines: [D-60]
supersedes: []
superseded_by: []
enforced_by:
  - consensus/tests/range_sync::a_failed_range_fetch_is_retried_with_a_new_fetch
  - node::fetch::tests::retries_rotate_and_only_the_asked_peer_answers_in_time
  - sim/tests/sync::ranges_survive_peers_that_withhold_sync_and_a_lossy_network
---

# D-68: Fetch timeouts: the runtime reports FetchFailed when an ancestor or range fetch gets no

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from the D-60 design and the timeout fix. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-60](D-60-lagging-catch-up-in-m3-when-a-node-sees-certificates-beyond.md).

## Options considered

Not recorded when decided.

## Decision

Fetch timeouts (D-60): the runtime reports `FetchFailed` when an ancestor or range fetch gets no response within 4Δ; the reducer retries with another peer

## Consequences

Lost or withheld sync responses no longer stall a fetch; this is the contract's existing meaning of `FetchFailed`.

## Confirmation

Checked by:

- `consensus/tests/range_sync::a_failed_range_fetch_is_retried_with_a_new_fetch`
- `node::fetch::tests::retries_rotate_and_only_the_asked_peer_answers_in_time`
- `sim/tests/sync::ranges_survive_peers_that_withhold_sync_and_a_lossy_network`
