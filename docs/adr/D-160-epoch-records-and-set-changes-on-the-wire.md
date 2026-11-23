---
id: D-160
title: Epoch records and set changes on the wire
status: accepted
date: 2026-11-13
deciders: [maintainer]
area: types
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - types::epoch::tests::an_epoch_record_round_trips_open_and_closed
  - types::epoch::tests::a_set_change_has_one_encoding
  - tools/vectors/gen.py
---

# D-160: Epoch records and set changes on the wire

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-13, from E6.2, version 2. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Epoch records and set changes on the wire (E6.2): `EpochRecord = epoch u64 ‖ first_height u64 ‖ validators ‖ closing Option<block_id>`, its set hash derived from the set and never stored; `SetChange = next_epoch u64 ‖ validators ‖ signers SignerBitmap ‖ signatures Vec<[64]>`, the signature count equal to the signers; validators encoded as in genesis, at most 128; the statement's `set_hash` is the leader schedule's hash of the next set with its epoch number

## Consequences

A record cannot disagree with itself, and the set change's hash is the one D-13 already uses.

## Confirmation

Checked by:

- `types::epoch::tests::an_epoch_record_round_trips_open_and_closed`
- `types::epoch::tests::a_set_change_has_one_encoding`
- `tools/vectors/gen.py`
