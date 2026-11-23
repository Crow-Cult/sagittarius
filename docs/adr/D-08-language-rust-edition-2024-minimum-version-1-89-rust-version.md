---
id: D-08
title: Language: Rust, edition 2024, minimum version 1.89 (rust-version in the workspace manifest)
status: accepted
date: 2026-10-30
deciders: [maintainer]
area: tooling
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - Cargo.toml
---

# D-08: Language: Rust, edition 2024, minimum version 1.89 (rust-version in the workspace manifest)

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-10-30, from M0 and M1. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Language: Rust, edition 2024, minimum version 1.89 (`rust-version` in the workspace manifest)

## Consequences

Cargo workspace with `sagittarius-<module>` crates; `unsafe` forbidden by workspace lints. Pin an exact toolchain when CI is added.

## Confirmation

Checked by:

- `Cargo.toml`
