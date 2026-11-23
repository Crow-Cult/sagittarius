---
id: D-17
title: Toy transaction envelope: Ed25519-signed, account ID = domain-separated hash of the public
status: accepted
date: 2026-10-31
deciders: [maintainer]
area: types
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - types::transaction::tests::signed_transaction_verifies_and_binds_every_field
  - mempool/tests/mempool::admission_checks_encoding_signature_nonce_window_and_duplicates
---

# D-17: Toy transaction envelope: Ed25519-signed, account ID = domain-separated hash of the public

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-10-31, from M0 and M1. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Toy transaction envelope: Ed25519-signed, account ID = domain-separated hash of the public key, strictly sequential `u64` nonce, no fees

## Consequences

Execution rejects stale or gapped nonces deterministically. Fees are added with the order-book specification.

## Confirmation

Checked by:

- `types::transaction::tests::signed_transaction_verifies_and_binds_every_field`
- `mempool/tests/mempool::admission_checks_encoding_signature_nonce_window_and_duplicates`
