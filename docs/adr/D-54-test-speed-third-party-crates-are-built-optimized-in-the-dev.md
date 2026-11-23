---
id: D-54
title: Test speed: third-party crates are built optimized in the dev profile
status: accepted
date: 2026-11-03
deciders: [maintainer]
area: tooling
kind: infrastructure
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - Cargo.toml
---

# D-54: Test speed: third-party crates are built optimized in the dev profile

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-03, from M3, the simulator. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Test speed: third-party crates are built optimized in the dev profile (`[profile.dev.package."*"] opt-level = 3`); workspace crates stay unoptimized with debug assertions

## Consequences

Real Ed25519 stays in every test and scenario at a fraction of the cost; dependency builds take longer once and are cached.

## Confirmation

Checked by:

- `Cargo.toml`
