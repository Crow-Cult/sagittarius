---
id: D-29
title: Sync has two requests: ancestors of a block ID, and committed blocks by height range
status: accepted
date: 2026-10-31
deciders: [maintainer]
area: consensus
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - consensus/tests/reducer::sync_requests_are_answered_from_the_tree
  - types::message::tests::sync_limits_are_enforced_while_decoding
  - consensus/tests/range_sync::committed_range_requests_go_to_storage
---

# D-29: Sync has two requests: ancestors of a block ID, and committed blocks by height range

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-10-31, from M0 and M1. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Sync has two requests: ancestors of a block ID, and committed blocks by height range; responses are bounded and carry a certificate for the last block

## Consequences

Covers missing parents (M2) and catch-up (M4) with one message pair. Encodings in [protocol](protocol.md#sync-and-the-message-envelope).

## Confirmation

Checked by:

- `consensus/tests/reducer::sync_requests_are_answered_from_the_tree`
- `types::message::tests::sync_limits_are_enforced_while_decoding`
- `consensus/tests/range_sync::committed_range_requests_go_to_storage`
