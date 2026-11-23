---
id: D-90
title: Node binary and configuration: one binary, sagittarius-node, with keygen, genesis
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: node
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - node/tests/cli::keygen_genesis_and_tx_compose
  - node::config::tests::a_full_file_parses_and_resolves_paths
  - node::config::tests::defaults_and_errors
  - node/tests/cli::bad_usage_exits_with_two
---

# D-90: Node binary and configuration: one binary, sagittarius-node, with keygen, genesis

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E4.5, the node binary and operations. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Node binary and configuration: one binary, `sagittarius-node`, with `keygen`, `genesis`, and `run --config node.toml`. `node.toml` holds local settings only (data directory, listen and API addresses, peers, key paths, log level and format, mempool limits); the genesis file is the canonical `GenesisConfig` bytes in hex, so the chain ID is the hash of exactly what is distributed. `toml` and `serde` are node-only dependencies

## Consequences

Operators edit one readable file; the chain's identity has a single representation that cannot drift from what nodes hash.

## Confirmation

Checked by:

- `node/tests/cli::keygen_genesis_and_tx_compose`
- `node::config::tests::a_full_file_parses_and_resolves_paths`
- `node::config::tests::defaults_and_errors`
- `node/tests/cli::bad_usage_exits_with_two`
