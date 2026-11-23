---
id: D-142
title: Validator keys must be canonically encoded
status: accepted
date: 2026-11-10
deciders: [maintainer]
area: crypto
kind: code
refines: [D-139]
supersedes: []
superseded_by: []
enforced_by:
  - crypto/tests/zip215::validators_need_canonical_keys_signature_checks_do_not
  - crypto/tests/zip215::small_order_keys_are_refused_although_zip215_would_accept_them
  - config::genesis::tests::rejects_each_class_of_invalid_genesis
---

# D-142: Validator keys must be canonically encoded

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-10, from the verification review. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-139](D-139-zip-215-implementation-single-checks-use-ed25519-zebra-4-2.md).

## Options considered

Not recorded when decided.

## Decision

Validator keys must be canonically encoded (found in the review of the invariant matrix; refines D-139): registration (genesis now, set changes in M6) refuses a key whose bytes are not the canonical encoding of its point (`KeyError::NonCanonical`). Signature checks and transaction senders stay pure ZIP-215

## Consequences

ZIP-215 accepts non-canonical encodings, so one point could otherwise hold two validator IDs. Nobody knows a secret key for the points that have such encodings, so it was dead stake, not a safety break; the rule makes "one point, one validator" literal before on-chain registration exists.

## Confirmation

Checked by:

- `crypto/tests/zip215::validators_need_canonical_keys_signature_checks_do_not`
- `crypto/tests/zip215::small_order_keys_are_refused_although_zip215_would_accept_them`
- `config::genesis::tests::rejects_each_class_of_invalid_genesis`
