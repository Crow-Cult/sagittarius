---
id: D-91
title: Keys: keygen writes consensus.key (Ed25519 seed) and noise.key
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: node
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - node::keys::tests::generated_keys_load_and_are_never_overwritten
  - node::keys::tests::loose_permissions_test_seeds_and_junk_are_refused
---

# D-91: Keys: keygen writes consensus.key (Ed25519 seed) and noise.key

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E4.5, the node binary and operations. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Keys: `keygen` writes `consensus.key` (Ed25519 seed) and `noise.key` (X25519 private key) as hex files with mode 0600, from the operating system's random source, and prints the public keys. The node refuses key files readable by group or others, refuses the deterministic test seeds, and never logs key material. Signing stays behind the `Signer` trait, so a remote signer can replace the file later

## Consequences

Real keys never come from test code; mistakes in file permissions stop the node before it signs; the durable-intent path is unchanged for a future remote signer.

## Confirmation

Checked by:

- `node::keys::tests::generated_keys_load_and_are_never_overwritten`
- `node::keys::tests::loose_permissions_test_seeds_and_junk_are_refused`
