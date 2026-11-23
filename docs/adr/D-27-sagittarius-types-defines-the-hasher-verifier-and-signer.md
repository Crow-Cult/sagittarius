---
id: D-27
title: sagittarius-types defines the Hasher, Verifier, and Signer traits, the hash Domain list
status: accepted
date: 2026-10-31
deciders: [maintainer]
area: types
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - scripts/check_core_deps.py
  - crypto/tests/validator_set::genesis_set_from_real_keys
  - scripts/check_adr.py
---

# D-27: sagittarius-types defines the Hasher, Verifier, and Signer traits, the hash Domain list

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-10-31, from M0 and M1. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

`sagittarius-types` defines the `Hasher`, `Verifier`, and `Signer` traits, the hash `Domain` list, and generic certificate, block, and proposal verification; `sagittarius-crypto` implements the traits

## Consequences

Trusted wrappers (`VerifiedQc`, `VerifiedTc`, `ValidatedBlock`, `ValidatedProposal`) are constructed only by that verification code. `types` keeps zero dependencies.

## Confirmation

Checked by:

- `scripts/check_core_deps.py`
- `crypto/tests/validator_set::genesis_set_from_real_keys`
