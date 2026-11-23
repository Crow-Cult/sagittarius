---
id: D-10
title: Hash: BLAKE3, domain-separated with derive_key mode and a fixed context string per domain
status: accepted
date: 2026-10-30
deciders: [maintainer]
area: crypto
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - crypto::hash::tests::golden_vectors
  - crypto::hash::tests::same_bytes_hash_differently_per_domain
  - types::domain::tests::context_strings_are_distinct
  - tools/vectors/gen.py
---

# D-10: Hash: BLAKE3, domain-separated with derive_key mode and a fixed context string per domain

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-10-30, from M0 and M1. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Hash: BLAKE3, domain-separated with `derive_key` mode and a fixed context string per domain

## Consequences

IDs, payload hashes, and signing digests. Context strings are part of the protocol version.

## Confirmation

Checked by:

- `crypto::hash::tests::golden_vectors`
- `crypto::hash::tests::same_bytes_hash_differently_per_domain`
- `types::domain::tests::context_strings_are_distinct`
- `tools/vectors/gen.py`
