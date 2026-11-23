---
id: D-183
title: enforced_by may also name configuration files that a tool enforces
status: accepted
date: 2026-11-23
deciders: [maintainer]
area: process
kind: intent
refines: [D-179]
supersedes: []
superseded_by: []
enforced_by:
  - scripts/check_adr.py
---

# D-183: enforced_by may also name configuration files that a tool enforces

## Context and problem

D-179 lets `enforced_by` name tests, scripts under `scripts/` and `tools/`, TLC
configurations, or `review`. Migrating the decision log (E7.2) found decisions
that no test or script checks but a tool does, from a configuration file in
the repository: the toolchain version and the ban on `unsafe` (D-08) are
workspace lints in `Cargo.toml` that the compiler enforces; the dependency
policy (D-74) is `deny.toml`, which `cargo deny` checks in CI; the CI setup
(D-30) and the dev-profile optimization (D-54) live in
`.github/workflows/ci.yml` and `Cargo.toml`. D-179 is accepted, so its text
does not change; this record refines it.

## Options considered

1. **Allow any repository file a tool enforces** as an `enforced_by` entry,
   checked for existence like scripts.
2. **Mark those decisions `review`**, which leaves code-visible decisions
   that a tool does check counted as unenforced.
3. **Write a test for each** that reads the configuration file, which
   duplicates what the compiler and `cargo deny` already check.

## Decision

An `enforced_by` entry may also be the path of a repository file that a tool
run in CI enforces: `Cargo.toml` (compiler lints, profiles), a crate's
`clippy.toml` (clippy's disallowed types and methods), `deny.toml`
(`cargo deny`), `rust-toolchain.toml` and files under `.github/workflows/`.
The checker (E7.3) accepts such a path when the file exists, like a script.

## Consequences

- Good: the decisions that the compiler, `cargo deny` or CI enforce are
  counted as enforced, which they are.
- Bad: an entry naming a configuration file shows where the rule lives, not
  that the rule still says what the decision says; a reviewer checks that
  when the file changes.

## Confirmation

`scripts/check_adr.py` (E7.3) accepts exactly these paths besides tests,
scripts, tools and TLC configurations, and refuses any other.
