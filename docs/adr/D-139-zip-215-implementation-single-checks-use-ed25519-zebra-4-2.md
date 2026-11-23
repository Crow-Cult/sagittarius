---
id: D-139
title: ZIP-215 implementation: single checks use ed25519-zebra 4.2
status: accepted
date: 2026-11-09
deciders: [maintainer]
area: crypto
kind: code
refines: [D-12, D-137]
supersedes: []
superseded_by: []
enforced_by:
  - crypto/tests/zip215::rust_matches_the_independent_python_verdicts
  - crypto/tests/zip215::a_non_canonical_s_is_refused
---

# D-139: ZIP-215 implementation: single checks use ed25519-zebra 4.2

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-09, from E5.6, signatures. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-12](D-12-signatures-individual-ed25519-via-ed25519-dalek-strict.md), [D-137](D-137-ed25519-validity-every-signature-is-checked-under-zip-215.md).

## Options considered

Not recorded when decided.

## Decision

ZIP-215 implementation (E5.6, refines D-137): single checks use `ed25519-zebra` 4.2, the Zcash Foundation's ZIP-215 reference, on the curve25519-dalek 4 already in the tree; signing stays on `ed25519-dalek`. A key is any encoding of a curve point, canonical or not, and is refused if its point has small order; `R` is any encoding of a curve point; `s` must be canonical; a signature is valid when `[8][s]B = [8]R + [8][k]A` with `k = SHA-512(R ‖ A ‖ digest)`. The batch equation is ours (`crypto/batch.rs`, the sum of the single equations), because the reference's batch orders signatures through a randomly seeded hash map

## Consequences

One audited rule for single checks, no second curve library and no `getrandom`. Our batch is cross-checked against the reference's single check and against an independent Python verifier over 66 edge cases (`crypto/tests/vectors/zip215.txt`).

## Confirmation

Checked by:

- `crypto/tests/zip215::rust_matches_the_independent_python_verdicts`
- `crypto/tests/zip215::a_non_canonical_s_is_refused`
