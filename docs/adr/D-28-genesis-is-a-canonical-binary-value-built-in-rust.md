---
id: D-28
title: Genesis is a canonical binary value built in Rust
status: accepted
date: 2026-10-31
deciders: [maintainer]
area: types
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - config::genesis::tests::default_config_validates_and_round_trips
  - config::genesis::tests::rejects_each_class_of_invalid_genesis
  - tools/vectors/gen.py
---

# D-28: Genesis is a canonical binary value built in Rust

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-10-31, from M0 and M1. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Genesis is a canonical binary value built in Rust; no human-readable format in M1

## Consequences

The chain ID hashes exactly the bytes nodes validate. A text format is M4 tooling and must convert to the same bytes.

## Confirmation

Checked by:

- `config::genesis::tests::default_config_validates_and_round_trips`
- `config::genesis::tests::rejects_each_class_of_invalid_genesis`
- `tools/vectors/gen.py`
