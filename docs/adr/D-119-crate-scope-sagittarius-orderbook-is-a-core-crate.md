---
id: D-119
title: Crate scope: sagittarius-orderbook is a core crate
status: accepted
date: 2026-11-07
deciders: [maintainer]
area: orderbook
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - scripts/check_core_deps.py
  - scripts/check_adr.py
  - crates/orderbook/clippy.toml
---

# D-119: Crate scope: sagittarius-orderbook is a core crate

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-07, from E5.2, the engine. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Only what the log's own text states:

- checked in CI) owning market configuration, balances and supply, the books, the D-112 phases over a block's admitted actions, the body and receipt encodings, the state elements and accumulator, and the snapshot;

## Decision

Crate scope: `sagittarius-orderbook` is a core crate (no I/O, no clock; checked in CI) owning market configuration, balances and supply, the books, the D-112 phases over a block's admitted actions, the body and receipt encodings, the state elements and accumulator, and the snapshot; E5.3 only adds envelopes, nonces, genesis and the `Executor` trait

## Consequences

Conservation, fees and phases are tested where they are enforced; the executor stays thin.

## Confirmation

Checked by:

- `scripts/check_core_deps.py`
