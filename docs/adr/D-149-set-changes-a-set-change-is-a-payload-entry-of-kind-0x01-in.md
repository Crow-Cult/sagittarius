---
id: D-149
title: Set changes: a set change is a payload entry of kind 0x01 in protocol version 2
status: accepted
date: 2026-11-13
deciders: [maintainer]
area: protocol
kind: code
refines: [D-135]
supersedes: []
superseded_by: []
enforced_by:
  - testkit/tests/epochs::a_quorum_signed_change_is_pending_and_a_second_is_refused
  - testkit/tests/epochs::quorum_is_power_not_count
  - types::epoch::tests::a_set_change_has_one_encoding
  - spec/tla/epochs.cfg
---

# D-149: Set changes: a set change is a payload entry of kind 0x01 in protocol version 2

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-13, from E6.1, epochs. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-135](D-135-epoch-reconfiguration.md).

## Options considered

Not recorded when decided.

## Decision

Set changes (E6.1; refines D-135): a set change is a payload entry of kind `0x01` in protocol version 2 (entries gain a kind byte; `0x00` is a transaction) carrying the next epoch number, the full next validator set, and signatures by more than two thirds of the current epoch's power over `context ‖ epoch ‖ next_epoch ‖ set_hash` in a new domain; anyone may submit it; the first valid one for the next epoch committed within the epoch becomes pending, later ones are refused

## Consequences

No administrator key exists to become a permanent backdoor; the outgoing set already guards safety, so it guards membership. A full set needs no order rule between changes, and its hash is the one the leader schedule already uses. A kind byte keeps set changes out of both applications' transaction formats.

## Confirmation

Checked by:

- `testkit/tests/epochs::a_quorum_signed_change_is_pending_and_a_second_is_refused`
- `testkit/tests/epochs::quorum_is_power_not_count`
- `types::epoch::tests::a_set_change_has_one_encoding`
- `spec/tla/epochs.cfg`
