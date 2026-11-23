---
id: D-163
title: Key rule in execution: Verifier::check_key applies the D-142 registration rule
status: accepted
date: 2026-11-13
deciders: [maintainer]
area: execution
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - crypto/tests/zip215::validators_need_canonical_keys_signature_checks_do_not
  - testkit/tests/epochs::each_refusal_is_its_own_receipt_and_changes_nothing
---

# D-163: Key rule in execution: Verifier::check_key applies the D-142 registration rule

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-13, from E6.3, set changes in execution. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Key rule in execution (E6.3): `Verifier::check_key` applies the D-142 registration rule (usable and canonical) to every key of a set change, and validator IDs are derived with the executor's hasher as genesis derives them

## Consequences

Executors stay generic over their hasher and verifier, and genesis and set changes refuse the same keys.

## Confirmation

Checked by:

- `crypto/tests/zip215::validators_need_canonical_keys_signature_checks_do_not`
- `testkit/tests/epochs::each_refusal_is_its_own_receipt_and_changes_nothing`
