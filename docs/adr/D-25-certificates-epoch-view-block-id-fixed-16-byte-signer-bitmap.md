---
id: D-25
title: Certificates: epoch, view, (block ID), fixed 16-byte signer bitmap, proof tag
status: accepted
date: 2026-10-31
deciders: [maintainer]
area: types
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - types::cert::tests::rejects_malformed_certificates
  - types::cert::tests::codec_round_trips_and_rejects_unknown_tags
  - types::bitmap::tests::encodes_as_sixteen_big_endian_bytes
  - tools/vectors/gen.py
---

# D-25: Certificates: epoch, view, (block ID), fixed 16-byte signer bitmap, proof tag

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-10-31, from M0 and M1. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Certificates: epoch, view, (block ID), fixed 16-byte signer bitmap, proof tag, signatures in bitmap order; no validator set hash

## Consequences

Encodings in [protocol](protocol.md#encodings-and-signed-bytes).

## Confirmation

Checked by:

- `types::cert::tests::rejects_malformed_certificates`
- `types::cert::tests::codec_round_trips_and_rejects_unknown_tags`
- `types::bitmap::tests::encodes_as_sixteen_big_endian_bytes`
- `tools/vectors/gen.py`
