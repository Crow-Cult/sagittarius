---
id: D-161
title: The system section: on version 2 chains executed state holds the current epoch's validator
status: accepted
date: 2026-11-13
deciders: [maintainer]
area: execution
kind: code
refines: [D-149, D-152]
supersedes: []
superseded_by: []
enforced_by:
  - testkit/tests/epochs::the_pending_set_takes_over_at_the_boundary
  - testkit/tests/epochs::the_exchange_executes_set_changes_too
---

# D-161: The system section: on version 2 chains executed state holds the current epoch's validator

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-13, from E6.3, set changes in execution. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-149](D-149-set-changes-a-set-change-is-a-payload-entry-of-kind-0x01-in.md), [D-152](D-152-epoch-change-proof-at-boundary-heights-the-state-claim-also.md).

## Options considered

Not recorded when decided.

## Decision

The system section (E6.3; refines D-149, D-152): on version 2 chains executed state holds the current epoch's validator set and the set pending for the next epoch, as two state elements (`0x10 ‖ epoch ‖ validators`, `0x11 ‖ next_epoch ‖ validators`) whose multiset hash is added lane-wise to the application's in the state root; execution takes the epoch from the height (`(h − 1) / L`), and executing an epoch's first block moves the pending set, or with none the same validators, into the current one; the boundary claim's `next_set_hash` comes from this state

## Consequences

A snapshot alone tells a syncing node which set signs next, the state root commits to it, and finalized heights map to epochs exactly under B1 and B2. Versions 0 and 1 keep their roots.

## Confirmation

Checked by:

- `testkit/tests/epochs::the_pending_set_takes_over_at_the_boundary`
- `testkit/tests/epochs::the_exchange_executes_set_changes_too`
