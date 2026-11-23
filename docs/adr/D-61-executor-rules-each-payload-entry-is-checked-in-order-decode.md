---
id: D-61
title: Executor rules: each payload entry is checked in order: decode, then signature, then nonce
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: execution
kind: code
refines: [D-52]
supersedes: []
superseded_by: []
enforced_by:
  - execution/tests/executor::each_rule_yields_its_receipt_in_payload_order
  - orderbook/tests/executor::admission_follows_d61_and_applied_receipts_carry_every_action
  - execution::receipt::tests::receipts_round_trip_and_unknown_tags_fail
---

# D-61: Executor rules: each payload entry is checked in order: decode, then signature, then nonce

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E3.1 to E3.4. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-52](D-52-toy-executor-a-transaction-body-is-a-canonical-list-of-put.md).

## Options considered

Not recorded when decided.

## Decision

Executor rules (refines D-52): each payload entry is checked in order: decode, then signature, then nonce, then body. A correctly signed transaction at the right nonce whose body does not decode still advances the nonce and gets `Malformed`. Body limits are 16 operations, 64-byte keys, and 1 KiB values; an empty body only advances the nonce. The root is hashed under a new domain, `sagittarius 2026-11-04 v0 state-root`, over `height ‖ block_id ‖ entries ‖ nonces` (sorted, `u32`-counted). Golden vectors for the body, receipts, and root come from the independent Python generator. `sagittarius-execution` is a core crate (no I/O; checked in CI)

## Consequences

A signed bad body cannot be replayed forever, the encodings are cross-checked like the M1 formats, and execution stays deterministic.

## Confirmation

Checked by:

- `execution/tests/executor::each_rule_yields_its_receipt_in_payload_order`
- `orderbook/tests/executor::admission_follows_d61_and_applied_receipts_carry_every_action`
- `execution::receipt::tests::receipts_round_trip_and_unknown_tags_fail`
