---
id: D-189
title: rust-toolchain.toml pins CI's exact toolchain for every local build
status: accepted
date: 2026-11-23
deciders: [maintainer]
area: tooling
kind: code
refines: [D-08]
supersedes: []
superseded_by: []
enforced_by:
  - rust-toolchain.toml
  - scripts/check_adr.py
---

# D-189: rust-toolchain.toml pins CI's exact toolchain for every local build

## Context and problem

D-08 makes Rust 1.89 the minimum (`rust-version` in `Cargo.toml`) and has CI
build with an exact toolchain, `RUST_TOOLCHAIN` in `.github/workflows/ci.yml`.
Nothing makes a local build use that toolchain: whatever `rustup` defaults to
is used. Clippy's lints change between releases and CI denies warnings, so a
contributor's clean local run does not predict CI's. The newcomer dry run of
the M7 exit gate (2026-11-23) ran on 1.97.0 for that reason, and so had the
maintainer's sandbox.

## Options considered

1. **A `rust-toolchain.toml` with the exact version**, which `rustup` and
   `cargo` honour in the repository, checked against CI's variable.
2. **Documentation only**: ask contributors to run `rustup override set`.
   Easy to miss, and invisible to tools.
3. **Drop the variable and let CI read the file.** One source, but D-08's CI
   setup and the toolchain action read the variable today.

## Decision

`rust-toolchain.toml` at the root names CI's exact toolchain (`channel`),
with `rustfmt` and `clippy` and the minimal profile. Its channel equals
`RUST_TOOLCHAIN` in `.github/workflows/ci.yml`; `scripts/check_adr.py` fails
when they differ. Upgrading the toolchain changes both in one pull request.

## Consequences

- Good: local formatting and lints are CI's; a toolchain upgrade is one
  reviewed change.
- Bad: the first build in a checkout downloads that toolchain; a machine that
  cannot reach `static.rust-lang.org` overrides it (`RUSTUP_TOOLCHAIN` or
  `cargo +stable`) and says so in its pull request.

## Confirmation

`scripts/check_adr.py` compares the two (its `--self-test` includes a
toolchain that drifts from CI's).
