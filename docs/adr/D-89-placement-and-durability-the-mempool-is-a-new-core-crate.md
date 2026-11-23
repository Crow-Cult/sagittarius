---
id: D-89
title: Placement and durability: the mempool is a new core crate, sagittarius-mempool
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: mempool
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - scripts/check_core_deps.py
  - mempool/tests/mempool::the_same_operations_give_the_same_pool
  - scripts/check_adr.py
  - crates/mempool/clippy.toml
---

# D-89: Placement and durability: the mempool is a new core crate, sagittarius-mempool

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E4.4, the mempool. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Placement and durability: the mempool is a new core crate, `sagittarius-mempool` (deterministic, no I/O and no clock: in-flight expiry counts views; checked by the CI core-dependency rule), used by the node runtime. Its contents are volatile: lost on restart, and clients resubmit. The simulator keeps its FIFO queues, so the M3 report does not change

## Consequences

The pool's rules are testable like the reducer's; nothing new is written to disk on the submission path.

## Confirmation

Checked by:

- `scripts/check_core_deps.py`
- `mempool/tests/mempool::the_same_operations_give_the_same_pool`
