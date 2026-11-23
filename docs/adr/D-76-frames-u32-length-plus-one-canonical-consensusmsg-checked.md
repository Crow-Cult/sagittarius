---
id: D-76
title: Frames: u32 length plus one canonical ConsensusMsg, checked against a per-kind cap derived
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: network
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - network::frame::tests::every_kind_round_trips_byte_by_byte_within_its_cap
  - network::frame::tests::caps_unknown_tags_and_garbage_are_errors
  - network/tests/transport::oversized_and_garbage_frames_close_the_session
  - consensus/tests/range_sync::sync_answers_fit_under_the_byte_cap
---

# D-76: Frames: u32 length plus one canonical ConsensusMsg, checked against a per-kind cap derived

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E4.1, the transport. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Frames: `u32` length plus one canonical `ConsensusMsg`, checked against a per-kind cap derived from genesis limits before reading the body. Sync responses are capped at `max(16 MiB, two maximal blocks plus a QC)` encoded; responders return fewer blocks to fit (committed ranges still end at a commit proof)

## Consequences

A peer cannot make a node buffer a 256 MiB response; the requester already handles short responses.

## Confirmation

Checked by:

- `network::frame::tests::every_kind_round_trips_byte_by_byte_within_its_cap`
- `network::frame::tests::caps_unknown_tags_and_garbage_are_errors`
- `network/tests/transport::oversized_and_garbage_frames_close_the_session`
- `consensus/tests/range_sync::sync_answers_fit_under_the_byte_cap`
