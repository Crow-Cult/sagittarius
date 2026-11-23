---
id: D-140
title: Batch coefficients: 128-bit chunks of BLAKE3 output, in key-derivation mode with context
status: accepted
date: 2026-11-09
deciders: [maintainer]
area: crypto
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - crypto::batch::tests::signatures_tuned_to_earlier_coefficients_do_not_pass
  - crypto/tests/zip215::errors_that_cancel_under_equal_coefficients_are_still_caught
---

# D-140: Batch coefficients: 128-bit chunks of BLAKE3 output, in key-derivation mode with context

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-09, from E5.6, signatures. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Batch coefficients: 128-bit chunks of BLAKE3 output, in key-derivation mode with context `sagittarius 2026-11-09 v0 batch-coefficients`, over the count and every `key ‖ digest ‖ signature` of the batch, in order. Batches are split into chunks of 128 (`batch::CHUNK`); a chunk whose equation fails is checked one signature at a time. The coefficients are not part of the protocol

## Consequences

A signer cannot choose signatures that cancel coefficients fixed by those same signatures. Deterministic, so the crypto crate stays free of randomness sources and the simulator replays batches. A bad signature costs at most its own chunk.

## Confirmation

Checked by:

- `crypto::batch::tests::signatures_tuned_to_earlier_coefficients_do_not_pass`
- `crypto/tests/zip215::errors_that_cancel_under_equal_coefficients_are_still_caught`
