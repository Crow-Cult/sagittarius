---
id: D-52
title: Toy executor: a transaction body is a canonical list of Put
status: accepted
date: 2026-11-03
deciders: [maintainer]
area: execution
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - execution/tests/executor::each_rule_yields_its_receipt_in_payload_order
  - execution::body::tests::encoding_is_fixed
  - execution/tests/executor::execution_is_deterministic_under_replay
---

# D-52: Toy executor: a transaction body is a canonical list of Put

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-03, from M3, the simulator. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Toy executor: a transaction body is a canonical list of `Put(key, value)` and `Delete(key)` operations on keys scoped to the sender's account. State is an ordered map; the state root is BLAKE3 over the canonical encoding of the applied height, block ID, sorted entries, and nonces. Receipts: applied, stale nonce, gapped nonce, bad signature, malformed

## Consequences

Deterministic and easy to cross-check; O(state) hashing per block is fine for the MVP and is replaced with the M5 state-root decision.

## Confirmation

Checked by:

- `execution/tests/executor::each_rule_yields_its_receipt_in_payload_order`
- `execution::body::tests::encoding_is_fixed`
- `execution/tests/executor::execution_is_deterministic_under_replay`
