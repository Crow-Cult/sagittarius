---
id: D-44
title: Messages enter as Input::Message { from, msg } with the decoded ConsensusMsg
status: accepted
date: 2026-11-03
deciders: [maintainer]
area: consensus
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - consensus/tests/reducer::identical_inputs_give_identical_effects
  - consensus/tests/tree::invalid_proposals_change_nothing
  - consensus/tests/reducer::a_valid_new_view_ends_the_leader_wait_and_invalid_ones_are_ignored
---

# D-44: Messages enter as Input::Message { from, msg } with the decoded ConsensusMsg

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-03, from E2.4, the reducer. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Messages enter as `Input::Message { from, msg }` with the decoded `ConsensusMsg`, and every signature and certificate is verified inside the reducer. `Broadcast` excludes the sender: the reducer applies its own proposal, vote (when it is the next leader), timeout, and TC directly. A fetch's `SyncRequest` uses the fetch ID as its request ID, so the response finds its fetch

## Consequences

The runtime stays thin (decode, route, persist, sign); verification is deterministic and replayed in traces. Sender authentication remains a transport job (M4).

## Confirmation

Checked by:

- `consensus/tests/reducer::identical_inputs_give_identical_effects`
- `consensus/tests/tree::invalid_proposals_change_nothing`
- `consensus/tests/reducer::a_valid_new_view_ends_the_leader_wait_and_invalid_ones_are_ignored`
