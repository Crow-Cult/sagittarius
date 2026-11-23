---
id: D-82
title: Node runtime: a new crate, sagittarius-node, holds a Tokio event loop that runs one reducer
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: node
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - node/tests/sync::four_nodes_commit_one_chain_and_execute_it
  - scripts/check_core_deps.py
  - scripts/check_adr.py
---

# D-82: Node runtime: a new crate, sagittarius-node, holds a Tokio event loop that runs one reducer

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E4.3, sync and recovery. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Node runtime: a new crate, `sagittarius-node`, holds a Tokio event loop that runs one reducer and executes its effects over the transport, the safety journal, the block store, the toy executor, and timers. E4.3 builds and tests it with validators in one process over loopback; E4.5 adds the binary, configuration, key handling, logs, and metrics; until E4.4, proposals carry empty payloads

## Consequences

Sync and recovery are proven end to end on real sockets, disks, and clocks, not only in the simulator.

## Confirmation

Checked by:

- `node/tests/sync::four_nodes_commit_one_chain_and_execute_it`
- `scripts/check_core_deps.py`
