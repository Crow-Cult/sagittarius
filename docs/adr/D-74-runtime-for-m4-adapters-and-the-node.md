---
id: D-74
title: Runtime for M4 adapters and the node
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: node
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - scripts/check_core_deps.py
  - deny.toml
---

# D-74: Runtime for M4 adapters and the node

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E4.1, the transport. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Runtime for M4 adapters and the node: Tokio, one major version, checked by `cargo-deny`. Core crates stay free of it (CI core-deps check)

## Consequences

One runtime for transport, timers, the submission endpoint, and the node loop; the reducer is unchanged.

## Confirmation

Checked by:

- `scripts/check_core_deps.py`
- `deny.toml`
