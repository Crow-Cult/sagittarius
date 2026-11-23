---
id: D-137
title: Ed25519 validity: every signature is checked under ZIP-215
status: accepted
date: 2026-11-09
deciders: [maintainer]
area: crypto
kind: code
refines: [D-12, D-106]
supersedes: []
superseded_by: []
enforced_by:
  - crypto/tests/zip215::small_order_and_non_canonical_r_are_valid_under_zip215
  - crypto/tests/zip215::batches_answer_exactly_as_single_checks
  - crypto/tests/zip215::rust_matches_the_independent_python_verdicts
---

# D-137: Ed25519 validity: every signature is checked under ZIP-215

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-09, from the open choices. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-12](D-12-signatures-individual-ed25519-via-ed25519-dalek-strict.md), [D-106](D-106-signature-checks-each-node-checks-a-transaction-s-signature.md).

## Options considered

Not recorded when decided.

## Decision

Ed25519 validity (refines D-106, which left batch verification open): every signature is checked under ZIP-215, so single and batch checks accept exactly the same signatures and independent implementations can match them. Cache misses are batch-verified, in mempool batches and in blocks; the D-106 cache stays. Public keys of small order stay rejected by a separate deterministic check. The change is made under genesis protocol version 1 because no long-lived network exists yet

## Consequences

Changing validity is free before launch and needs a protocol-version bump after it. Batching roughly halves signature CPU, which bounds throughput (D-109). Transaction IDs exclude the signature, so ZIP-215's encoding malleability cannot change them, and nonces stop a re-encoded transaction from applying twice.

## Confirmation

Checked by:

- `crypto/tests/zip215::small_order_and_non_canonical_r_are_valid_under_zip215`
- `crypto/tests/zip215::batches_answer_exactly_as_single_checks`
- `crypto/tests/zip215::rust_matches_the_independent_python_verdicts`
