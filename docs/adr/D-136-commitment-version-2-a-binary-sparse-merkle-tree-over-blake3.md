---
id: D-136
title: Commitment version 2: a binary sparse Merkle tree over BLAKE3(key)
status: accepted
date: 2026-11-09
deciders: [maintainer]
area: execution
kind: intent
refines: [D-129]
supersedes: []
superseded_by: []
enforced_by:
  - review
---

# D-136: Commitment version 2: a binary sparse Merkle tree over BLAKE3(key)

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-09, from the open choices. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-129](D-129-commitment-version-1-is-the-lthash16-state-root-of-d-99-d.md).

## Options considered

Not recorded when decided.

## Decision

Commitment version 2 (resolves "Single-entry state proofs"; refines D-129): a binary sparse Merkle tree over `BLAKE3(key)`, kept beside the LtHash16 root, which stays version 1 for snapshot checks. Both are certified through the same `StateStatement` with its commitment byte. It is built when a proof or light-client API is scheduled

## Consequences

The structure is fixed now so later work has no open design question; no per-block hashing is spent before there is a consumer for proofs.

## Confirmation

Review: no test, script or model checks this decision yet; a reviewer checks changes against the Decision above.
