---
id: D-12
title: Signatures: individual Ed25519 via ed25519-dalek, strict verification
status: accepted
date: 2026-10-30
deciders: [maintainer]
area: crypto
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - crypto::ed25519::tests::rejects_wrong_key_and_tampered_statement
  - crypto::ed25519::tests::rejects_weak_and_malformed_keys
---

# D-12: Signatures: individual Ed25519 via ed25519-dalek, strict verification

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-10-30, from M0 and M1. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Signatures: individual Ed25519 via `ed25519-dalek`, strict verification

## Consequences

Signs the 32-byte domain-separated BLAKE3 digest of the canonical statement. Weak (small-order) keys rejected at registration. Aggregation remains a future proof variant.

## Confirmation

Checked by:

- `crypto::ed25519::tests::rejects_wrong_key_and_tampered_statement`
- `crypto::ed25519::tests::rejects_weak_and_malformed_keys`
