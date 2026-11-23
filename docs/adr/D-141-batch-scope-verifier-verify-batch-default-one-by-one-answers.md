---
id: D-141
title: Batch scope: Verifier::verify_batch (default: one by one) answers for every check exactly
status: accepted
date: 2026-11-09
deciders: [maintainer]
area: crypto
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - crypto/tests/zip215::batches_answer_exactly_as_single_checks
  - crypto/tests/validator_set::certificates_check_their_signatures_as_a_batch
---

# D-141: Batch scope: Verifier::verify_batch (default: one by one) answers for every check exactly

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-09, from E5.6, signatures. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Batch scope: `Verifier::verify_batch` (default: one by one) answers for every check exactly as `verify` would. Quorum, timeout and state certificates check their signatures as one batch and name the lowest signer whose signature fails; transactions are batch-checked when the node warms its cache (client and gossip batches, proposal payloads) and when a block executes (`Transaction::verify_entries`, one batch per block, so sync and replay batch too). New metrics `signature_batched_total` and `signature_batch_fallbacks_total`

## Consequences

Certificates hold up to 128 signatures at the D-15 limit, where batching saves the most. Executing with one batch per block keeps one check per transaction whatever the verifier.

## Confirmation

Checked by:

- `crypto/tests/zip215::batches_answer_exactly_as_single_checks`
- `crypto/tests/validator_set::certificates_check_their_signatures_as_a_batch`
