---
id: D-154
title: Protocol version 2 and decoding by version
status: accepted
date: 2026-11-13
deciders: [maintainer]
area: types
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - testkit/tests/versions::version_0_and_1_chains_keep_their_encoding
  - testkit/tests/versions::version_2_blocks_carry_a_timestamp_and_need_a_version_2_decoder
---

# D-154: Protocol version 2 and decoding by version

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-13, from E6.2, version 2. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Only what the log's own text states:

- 2): decoders take the genesis `Wire` (protocol version, limits, and from version 2 the epoch length) instead of the limits alone;

## Decision

Protocol version 2 and decoding by version (E6.2): decoders take the genesis `Wire` (protocol version, limits, and from version 2 the epoch length) instead of the limits alone; version 2 adds the block timestamp after `epoch` in the header and `epoch_length` after the application in genesis; version 0 and 1 bytes are unchanged; the version is fixed at genesis, with no in-place upgrade

## Consequences

One encoding per version without a tag byte, and existing chains, data directories, golden vectors and reports stay valid byte for byte.

## Confirmation

Checked by:

- `testkit/tests/versions::version_0_and_1_chains_keep_their_encoding`
- `testkit/tests/versions::version_2_blocks_carry_a_timestamp_and_need_a_version_2_decoder`
