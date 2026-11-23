---
id: D-185
title: Core crates use no hashed collections, clocks, randomness or float arithmetic
status: accepted
date: 2026-11-23
deciders: [maintainer]
area: tooling
kind: code
refines: [D-01, D-89, D-119]
supersedes: []
superseded_by: []
enforced_by:
  - crates/types/clippy.toml
  - crates/crypto/clippy.toml
  - crates/safety/clippy.toml
  - crates/pacemaker/clippy.toml
  - crates/consensus/clippy.toml
  - crates/execution/clippy.toml
  - crates/mempool/clippy.toml
  - crates/orderbook/clippy.toml
  - scripts/check_adr.py
---

# D-185: Core crates use no hashed collections, clocks, randomness or float arithmetic

## Context and problem

The core crates (`types`, `crypto`, `safety`, `pacemaker`, `consensus`,
`execution`, `mempool`, `orderbook`) must give the same answers on every node
and in every replay (D-01, D-89, D-119). `scripts/check_core_deps.py` keeps
I/O crates out of them, but nothing checked the standard library: a std
`HashMap` iterates in a random order per process, and a clock or a float can
make two nodes disagree. The M5 exit gate relied on review for "no hash maps,
floats, clocks or randomness". A first scan found one: the signature-verdict
cache (D-106) used a `HashMap`, whose order never reached an answer.

## Options considered

1. **Clippy in each core crate**: `disallowed-types` and `disallowed-methods`
   in a per-crate `clippy.toml`, and `clippy::float_arithmetic` denied
   outside tests. Type-aware, so renamed imports and aliases are caught, and
   it runs in the existing clippy step.
2. **A token scan of the sources** in a script: no clippy configuration, but
   an alias or a renamed import slips through.

For the cache: switch to an ordered map, or exempt it with its own ADR.

## Decision

Each core crate has a `clippy.toml` that disallows `std::collections::HashMap`,
`HashSet` and `RandomState`, `std::time::Instant` and `SystemTime` with their
`now`, and `std::thread::sleep`; its crate root denies `clippy::float_arithmetic`
outside tests. The rule covers the crate's tests too, except a measurement
that times itself, which allows the clock lints locally with a reason (the
order-book and batch-verification speed tests). The signature cache uses a
`BTreeMap`. `scripts/check_adr.py` checks that every core crate has the
configuration and the crate-root attribute.

## Consequences

- Good: nondeterminism from the standard library fails CI instead of review.
- Bad: ordered maps cost more than hashed ones: the cache's hit path rose
  from about 0.5 to 0.65 µs at 262,144 entries, against roughly 50 µs for the
  verification it saves.
- Bad: clippy's lists must name each forbidden path; a new source of
  nondeterminism (another crate's clock) needs a new entry.

## Confirmation

Clippy with each core crate's `clippy.toml`, and `scripts/check_adr.py` for
their presence and the crate-root attribute.
