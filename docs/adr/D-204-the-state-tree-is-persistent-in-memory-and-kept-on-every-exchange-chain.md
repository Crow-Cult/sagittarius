---
id: D-204
title: The commitment version 2 tree is persistent and in memory, updated with the accumulator, rebuilt on restore, and kept on every exchange chain
status: accepted
date: 2026-11-24
deciders: [maintainer]
area: execution
kind: code
refines: [D-202, D-136, D-100]
supersedes: []
superseded_by: []
enforced_by:
  - execution::tree::tests::updates_match_the_definition_and_prove
  - execution::tree::tests::a_version_survives_later_updates
  - orderbook/tests/commitment_v2::rust_matches_the_independent_reference
  - orderbook/tests/model::engine_and_naive_model_agree
  - orderbook/tests/executor::a_restored_executor_rebuilds_the_tree_to_the_same_root_at_every_height
  - node/tests/exchange::a_validator_killed_mid_load_rebuilds_the_same_tree
  - scripts/devnet.py
---

# D-204: The commitment version 2 tree is persistent and in memory, updated with the accumulator, rebuilt on restore, and kept on every exchange chain

## Context and problem

D-202 specifies the tree; E8.2 builds it into the engine. Three choices
follow. How the tree holds its nodes: the proof API (E8.4) answers at the
newest *certified* height, which trails the executed tip by up to
`CERTIFY_EVERY` (10) heights, so the node needs the tree as it was there, not
only as it is. Which chains keep it before version 3 makes validators sign it
(D-203). And what a node killed mid-update recovers.

## Options considered

For the nodes: immutable nodes shared between versions (a persistent tree);
a mutable map from `(depth, prefix)` to hash, which holds only the tip and
would need an undo log or a copy per certified height; or versioned nodes on
disk in the Jellyfish style, with no rebuild on restart but a storage format
to decide and keep. For the chains: every exchange chain, or only behind a
node flag (later, protocol version 3). For crash tests: the executor alone,
or the executor and a running node.

## Decision

A persistent tree in memory, in `sagittarius-execution` (`tree::StateTree`)
beside `LtHash16`: nodes behind `Arc`, never changed once built, so an update
builds new nodes only on the paths it changes and shares the rest, and a
clone is a version that later updates leave as it was. The tree is generic:
it takes `(key, element)` pairs, and its verifier takes a function naming an
element's key, which the order book supplies (`element::key`, D-202's
identity prefixes).

`Exchange::commit` updates it from the same set of changed items as the
accumulator, in one batch per block sorted by path; an item whose element is
unchanged at commit changes neither (its removal and addition in the
accumulator cancel exactly). Every exchange chain keeps the tree whatever its
protocol version; only version 3 signs it (D-203). The key-value application
has none.

The tree is not stored. The snapshot format is unchanged, and restoring
builds the tree from the contents the commitment 1 root has just checked; a
node killed at any point, during an update included, loses only memory, and
its newest snapshot and the finalized blocks above it rebuild the same tree
(D-100, D-85). The node reports the root at its applied height as `tree_root`
in `/status`; it is not signed before E8.3.

This refines D-136, whose consequence was that no per-block hashing is spent
before there is a consumer for proofs: the consumer (E8.4) is scheduled, and
the cost is measured below before it ships.

## Consequences

- Good: keeping the tree as of a certified height costs one clone; the nodes
  a version holds alone are the paths changed since, about `log2 n` per
  changed element.
- Good: one code path on every exchange chain, and the benchmark measures the
  real cost.
- Good: nothing new on disk: no format, no migration, no crash point.
- Bad: the engine does about twice the work per action. On D-122's workload
  (a 10,000-order book) one core executes about 175,000 actions a second
  instead of 335,000; the target is 100,000. Per changed element the tree
  costs 2.6 µs at 10,000 elements and 14 µs at 1,000,000, against 1.0 to 1.3
  µs for the accumulator. From the rate of a node hash (0.15 µs), hashing is
  under half of that at 10,000 elements and under a sixth at a million; the
  rest is following, allocating and freeing nodes.
- Bad: on the benchmark (four validators sharing two cores), every target is
  still met, but at 4,000 tx/s p99 inclusion and finality about double
  against a run without the tree on the same host (`docs/verification.md`).
- Bad: about 300 bytes of memory per element (280 MiB per million), on top of
  the engine's own maps, and a full build on restore (1.6 s per million
  elements).
- Bad: version 2 chains pay for a root nobody signs.

## Confirmation

The tree's unit tests: incremental updates, block by block, equal D-202's
definition computed from scratch; every key proves what it holds and fails
against the previous root when it changed; tampered and truncated proofs
fail; a kept version proves its old values after later updates.
`orderbook/tests/commitment_v2.rs` recomputes all 35 vectors of D-202 with
the Rust tree, refuses the three bad proofs for the reference's reasons, and
signs the version 2 statement. The model test checks, after every random
block, the engine's tree against one built from scratch and every element of
the naive model's state against a proof. Crash tests: a restored executor
rebuilds the same root at every later height of six random chains, from every
height's snapshot and from genesis; a validator killed mid-load restarts from
a checkpoint and reports its peers' root, which every store replays to; the
devnet scenario checks all four processes report one root after a SIGKILL.
Cost: `execution/tests/tree_cost.rs` and `orderbook/tests/throughput.rs`
(release, ignored in CI) and `scripts/bench.py`; numbers in
`docs/verification.md`, "M8 coverage".
