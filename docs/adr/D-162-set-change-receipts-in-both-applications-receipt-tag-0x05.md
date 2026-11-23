---
id: D-162
title: Set-change receipts: in both applications receipt tag 0x05 ‖ outcome
status: accepted
date: 2026-11-13
deciders: [maintainer]
area: execution
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - testkit/tests/epochs::each_refusal_is_its_own_receipt_and_changes_nothing
  - execution::system::tests::outcomes_have_one_byte_each
---

# D-162: Set-change receipts: in both applications receipt tag 0x05 ‖ outcome

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-13, from E6.3, set changes in execution. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Set-change receipts (E6.3): in both applications receipt tag `0x05 ‖ outcome`, with outcomes `0` pending, `1` wrong epoch, `2` already pending, `3` invalid set, `4` no quorum (signers outside the current set or below `W − ⌊(W − 1)/3⌋` power), `5` bad signature, checked in that order with the signature batch last; an entry that does not decode is `Malformed`

## Consequences

Cheap checks first, so junk costs no signature checks; a forged signature is told apart from too few signers.

## Confirmation

Checked by:

- `testkit/tests/epochs::each_refusal_is_its_own_receipt_and_changes_nothing`
- `execution::system::tests::outcomes_have_one_byte_each`
