---
id: D-202
title: Commitment version 2 is a compact binary sparse Merkle tree over the exchange's elements, keyed by their identity, and its bare root is what validators sign
status: accepted
date: 2026-11-24
deciders: [maintainer]
area: execution
kind: code
refines: [D-136, D-129, D-99]
supersedes: []
superseded_by: []
enforced_by:
  - tools/vectors/gen.py
  - orderbook/tests/commitment_v2::rust_matches_the_independent_reference
---

# D-202: Commitment version 2 is a compact binary sparse Merkle tree over the exchange's elements, keyed by their identity, and its bare root is what validators sign

## Context and problem

M8 (D-197) has the browser verify its account's balances, nonce and orders
against a certified root. D-136 fixed the structure, a binary sparse Merkle
tree over `BLAKE3(key)` beside the LtHash16 root, and left the rest open: the
tree's layout, what a key is, how leaves and nodes are hashed, what the
signed root is, and what a proof looks like. The tree is updated every block
on a chain that meets 4,000 transactions a second, and its proofs travel to
browsers.

## Options considered

For the layout: a compact tree, where a lone element sits at the shortest
prefix of its path that is its own (as in Diem's and Aptos's sparse Merkle
trees); a full-depth tree with every leaf at depth 256 and precomputed empty
subtrees; a 16-ary tree in the Jellyfish style. For the signed root: the bare
tree root, or one wrapped like commitment 1, `BLAKE3(StateRoot, height ‖
block_id ‖ tree root)`.

## Decision

The compact layout, over the four kinds of state element of D-99 and
`orderbook.md`, exactly those the LtHash16 root covers. An element's key is
its identity prefix (nonce: account; balance: account and asset; supply:
asset; order: market and order ID), its path `BLAKE3(StateKey, key)` read
from the most significant bit, its leaf `BLAKE3(StateLeaf, path ‖
element)`. A node is `BLAKE3(StateNode, left ‖ right)`, an empty subtree 32
zero bytes, and a subtree with one element is that element's leaf. The three
domains are new (`sagittarius 2026-11-24 v0 state-key`, `state-leaf`,
`state-node`). The certified value under commitment byte 2 is the bare tree
root: the `StateStatement` (D-127) already signs the epoch, the height and the
block with it.

A proof is the siblings from the root down (at most 256) and what ends the
path: an empty subtree, or one element (at most 128 bytes), whose path must
agree with the asked path on as many bits as there are siblings. It proves
the element present when its key is the one asked, and absent otherwise. The
specification is in `docs/orderbook.md`, "Commitment version 2".

## Consequences

- Good: proofs of about `log2 n` hashes (14 siblings in the vectors' deepest
  case), and as many hashes per updated element, against 256 for a full-depth
  tree.
- Good: a light client checks a proof against exactly the value the
  validators signed; there is no wrapped root to recompute.
- Good: absence is provable, so a node cannot deny an order or a balance that
  exists, nor claim one that does not.
- Bad: a tree beside the multiset root costs memory and hashing every block;
  E8.2 measures it against the baseline.
- Bad: the depth varies with the keys, so proofs vary in length; a key's path
  is a hash, so an attacker grinding accounts can deepen one branch by about a
  bit per doubling of effort.

## Confirmation

`tools/vectors/gen.py` builds the tree and its proofs independently of the
Rust code and writes `crates/orderbook/tests/vectors/commitment_v2.txt`;
`gen.py --check` runs in CI. It refuses to write vectors whose proofs do not
verify, whose tampered proofs do, or whose root depends on the order of the
elements, or that accepts a proof over its bounds (257 siblings, an element
over 128 bytes). A randomized check of the reference (60 states up to 40 elements:
every member proven, tampered and truncated proofs refused, absent keys proven
absent and never present) passed 4,619 checks. Of six deliberate faults in the
reference verifier, the generator catches five (dropping the sibling bound
only once it checked the bound) and the randomized check three. The sixth, dropping the check that an ending element lies on the asked path,
changes no outcome: the verifier places siblings by the asked path's bits, so
an element off it already fails to reach the root. The check stays as defence
in depth and an early, explicit refusal. The Rust tree (E8.2, D-204)
recomputes every vector in `orderbook/tests/commitment_v2.rs`, and its
verifier refuses the three bad proofs for the same reasons (two that do not
reach the root, one off the path).
