---
id: D-30
title: CI runs on GitHub Actions with the toolchain pinned to 1.89.0
status: accepted
date: 2026-10-31
deciders: [maintainer]
area: tooling
kind: infrastructure
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - .github/workflows/ci.yml
---

# D-30: CI runs on GitHub Actions with the toolchain pinned to 1.89.0

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-10-31, from M0 and M1. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

CI runs on GitHub Actions with the toolchain pinned to 1.89.0

## Consequences

fmt, clippy with warnings denied, tests, `cargo-deny`, the core-crate I/O dependency check, the golden-vector cross-check, and TLC. Requiring CI on `main` is a branch-protection setting.

## Confirmation

Checked by:

- `.github/workflows/ci.yml`
