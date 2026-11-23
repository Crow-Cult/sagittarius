---
id: D-176
title: Re-gossip and idempotent submission
status: accepted
date: 2026-11-23
deciders: [maintainer]
area: node
kind: code
refines: [D-173]
supersedes: []
superseded_by: []
enforced_by:
  - node/tests/followers::a_set_change_swaps_a_validator_and_a_follower_at_the_boundary
  - node::set_change::tests::the_pool_is_bounded_proposes_for_the_next_epoch_and_prunes
---

# D-176: Re-gossip and idempotent submission

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-23, from the E6.5 follow-up fixes. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-173](D-173-submitting-set-changes-sagittarius-node-set-change-propose.md).

## Options considered

Not recorded when decided.

## Decision

Re-gossip and idempotent submission (E6.5 follow-up; refines D-173): a node re-sends the set-change entries its own operator submitted to the current set every 2 s while it holds them and no set is pending, and a receiver answers a held entry as known before any signature check; `POST /set-change` answers 200 `pending` when the executed pending set and next epoch are the entry's, and 400 `already-pending` only for a different change

## Consequences

The single send reached only peers whose sessions were up or queued; only the submitting node re-sends, so traffic stays one entry per 2 s per operator submission, and a retry after inclusion is not reported as an error.

## Confirmation

Checked by:

- `node/tests/followers::a_set_change_swaps_a_validator_and_a_follower_at_the_boundary`
- `node::set_change::tests::the_pool_is_bounded_proposes_for_the_next_epoch_and_prunes`
