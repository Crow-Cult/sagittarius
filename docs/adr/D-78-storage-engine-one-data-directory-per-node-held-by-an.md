---
id: D-78
title: Storage engine: one data directory per node, held by an exclusive OS lock
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: storage
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - storage/tests/store::a_directory_is_locked_and_bound_to_its_chain
  - node/tests/sync::a_data_directory_runs_one_node
---

# D-78: Storage engine: one data directory per node, held by an exclusive OS lock

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E4.2, storage. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Storage engine: one data directory per node, held by an exclusive OS lock (`std::fs::File::lock`) and a manifest naming the chain ID and format version; a directory of another chain or format is refused. The safety journal is a hand-written append-only file (D-79); the block store is `redb` 4 (pinned to 4.1, the last release building with the D-08 toolchain 1.89; pure Rust, ACID; it checksums its tree roots, and D-80 authenticates every stored value). Blocks not yet final are inserted without forcing them to disk; each finality batch is one durable transaction

## Consequences

Two processes or two chains can never share signing state; the safety-critical file is ours to the byte; atomic finality comes from a proven engine without a C++ toolchain.

## Confirmation

Checked by:

- `storage/tests/store::a_directory_is_locked_and_bound_to_its_chain`
- `node/tests/sync::a_data_directory_runs_one_node`
