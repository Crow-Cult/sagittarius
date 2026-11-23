---
id: D-106
title: Signature checks: each node checks a transaction's signature once
status: accepted
date: 2026-11-05
deciders: [maintainer]
area: node
kind: code
refines: [D-52, D-86]
supersedes: []
superseded_by: []
enforced_by:
  - crypto::cache::tests::same_answers_as_the_plain_verifier_and_only_successes_are_remembered
  - crypto::cache::tests::the_oldest_entries_are_forgotten_first
---

# D-106: Signature checks: each node checks a transaction's signature once

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-05, from E4.9, throughput. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-52](D-52-toy-executor-a-transaction-body-is-a-canonical-list-of-put.md), [D-86](D-86-mempool-per-sender-nonce-lanes.md).

## Options considered

Not recorded when decided.

## Decision

Signature checks (refines D-86, D-52 in the node): each node checks a transaction's signature once. A shared, bounded verifier memory (`CachedVerifier`, 262,144 verified signatures and 65,536 parsed public keys, oldest forgotten first) serves the mempool and the executor; only successes are remembered, keyed by BLAKE3 of key, digest and signature

## Consequences

Profiling showed 85% of a validator's CPU in Ed25519 checks, each transaction checked twice per node. The answers are those of `verify_strict`; only the cost changes. Batch verification (ZIP-215) stays a later decision because it changes which signatures are valid.

## Confirmation

Checked by:

- `crypto::cache::tests::same_answers_as_the_plain_verifier_and_only_successes_are_remembered`
- `crypto::cache::tests::the_oldest_entries_are_forgotten_first`
