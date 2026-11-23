---
id: D-99
title: Toy state root: an incremental multiset hash, LtHash16
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: execution
kind: code
refines: [D-52, D-61]
supersedes: []
superseded_by: []
enforced_by:
  - execution/tests/executor::the_root_commits_to_height_block_and_the_multiset_of_entries_and_nonces
  - tools/vectors/gen.py
---

# D-99: Toy state root: an incremental multiset hash, LtHash16

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E4.7, the fixes for the baseline misses. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-52](D-52-toy-executor-a-transaction-body-is-a-canonical-list-of-put.md), [D-61](D-61-executor-rules-each-payload-entry-is-checked-in-order-decode.md).

## Options considered

Only what the log's own text states:

- golden vectors come from the Python generator Execution cost per block follows the block's changes instead of the state size;

## Decision

Toy state root (refines D-52, D-61): an incremental multiset hash, LtHash16 (1,024 lanes of 16 bits from the BLAKE3 XOF of each element, added modulo 2^16 lane-wise), over the encodings of every entry `account ‖ key ‖ value` and every nonce `account ‖ u64`; adding an element adds its lanes, removing subtracts them. The root is BLAKE3 under the `state-root` domain over `height ‖ block_id ‖ accumulator`. Still local and uncertified (D-19); golden vectors come from the Python generator

## Consequences

Execution cost per block follows the block's changes instead of the state size; certified state roots remain an M5 decision.

## Confirmation

Checked by:

- `execution/tests/executor::the_root_commits_to_height_block_and_the_multiset_of_entries_and_nonces`
- `tools/vectors/gen.py`
