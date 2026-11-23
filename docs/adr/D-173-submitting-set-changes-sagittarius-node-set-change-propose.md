---
id: D-173
title: Submitting set changes: sagittarius-node set-change propose writes a change file from a
status: accepted
date: 2026-11-22
deciders: [maintainer]
area: node
kind: code
refines: [D-149, D-162]
supersedes: []
superseded_by: []
enforced_by:
  - node::set_change::tests::a_proposal_round_trips_signs_and_assembles_in_set_order
  - node/tests/followers::a_set_change_swaps_a_validator_and_a_follower_at_the_boundary
  - network::frame::tests::a_set_change_frame_is_version_2_only
  - scripts/devnet.py
---

# D-173: Submitting set changes: sagittarius-node set-change propose writes a change file from a

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-22, from E6.5, submission, the default and the simulator. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-149](D-149-set-changes-a-set-change-is-a-payload-entry-of-kind-0x01-in.md), [D-162](D-162-set-change-receipts-in-both-applications-receipt-tag-0x05.md).

## Options considered

Not recorded when decided.

## Decision

Submitting set changes (E6.5; D-149, D-162): `sagittarius-node set-change propose` writes a change file from a node's `GET /validators` (the executed epoch, its set in set order, the pending set) and the proposed set; each validator of the current set checks the file against its genesis and signs the statement offline with its own key (`sign`); `submit` assembles the signatures in set order and posts the entry to `POST /set-change` on one or more nodes. A node checks an entry with execution's rules against its executed state and answers `accepted`, `known`, or 400 with the refusal's name; it gossips an accepted entry once to the connected validators as `ConsensusMsg::SetChange` (tag `0x0B`, version 2 only), which receivers check the same way and never forward. A node holds at most 8 entries, puts the one for the next epoch first in its proposals while no set is pending, and drops the rest after each executed batch. The test-only `NodeSpec::set_changes` is gone; `/status` reports `epoch`, `follower` and `proposals_sent`, and metrics count entries held and refused

## Consequences

No key or governance path beyond D-149's quorum signatures: the tool only carries the statement between operators, and a node refuses whatever execution would refuse, so a refused entry never takes block space. Gossip is a shortcut: any node holding the entry proposes it when it leads, so one accepting node is enough.

## Confirmation

Checked by:

- `node::set_change::tests::a_proposal_round_trips_signs_and_assembles_in_set_order`
- `node/tests/followers::a_set_change_swaps_a_validator_and_a_follower_at_the_boundary`
- `network::frame::tests::a_set_change_frame_is_version_2_only`
- `scripts/devnet.py`
