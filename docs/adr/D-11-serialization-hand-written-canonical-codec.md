---
id: D-11
title: Serialization: hand-written canonical codec
status: accepted
date: 2026-10-30
deciders: [maintainer]
area: types
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - types::codec::tests::round_trips
  - types::codec::tests::rejects_trailing_bytes
  - testkit/tests/vectors::every_golden_encoding_is_the_only_encoding_of_its_value
  - tools/vectors/gen.py
---

# D-11: Serialization: hand-written canonical codec

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-10-30, from M0 and M1. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Serialization: hand-written canonical codec

## Consequences

Big-endian fixed-width integers, `u32` length prefixes checked against limits before allocation, one-byte enum and option tags, strict booleans, no trailing bytes.

## Confirmation

Checked by:

- `types::codec::tests::round_trips`
- `types::codec::tests::rejects_trailing_bytes`
- `testkit/tests/vectors::every_golden_encoding_is_the_only_encoding_of_its_value`
- `tools/vectors/gen.py`
