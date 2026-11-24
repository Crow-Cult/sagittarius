---
id: D-203
title: Protocol version 3 certifies commitment version 2 beside version 1 at every certified height
status: accepted
date: 2026-11-24
deciders: [maintainer]
area: protocol
kind: code
refines: [D-127, D-154, D-202]
supersedes: []
superseded_by: []
enforced_by:
  - consensus/tests/certify::version_3_certifies_each_commitment_separately
  - node/tests/version3::version_3_certifies_and_serves_both_roots
  - node/tests/version3::a_validator_far_behind_syncs_a_checkpoint_with_both_certificates
  - node/tests/version3::a_follower_whose_tree_root_differs_from_a_certificate_stops
  - node::checkpoint_sync::tests::a_version_3_checkpoint_carries_the_tree_certificate
  - sim/tests/exchange::a_node_with_a_wrong_tree_root_diverges_under_commitment_2_only
  - sim/tests/exchange::a_validator_that_signs_a_wrong_tree_root_is_outvoted
  - testkit/tests/vectors_v3::rust_matches_independent_python_v3_vectors
  - scripts/devnet.py
---

# D-203: Protocol version 3 certifies commitment version 2 beside version 1 at every certified height

## Context and problem

Commitment version 2 (D-202) is useful only once validators sign it. Signing
it changes what each validator sends at a certified height, so nodes that do
and do not sign it cannot share a chain: running version 2 chains must not
split while nodes upgrade. D-154 introduced version 2 the same way, with
decoding and rules by version.

## Options considered

1. **Protocol version 3.** Version 3 chains sign both statements; version 2
   chains are unchanged.
2. **A genesis flag on version 2.** No version bump, but a change to the
   version 2 genesis encoding, which older nodes would refuse or misread.
3. **Every version 2 chain.** No gate: running chains split during an
   upgrade.

## Decision

Option 1. On protocol version 3, after executing a certified height, every
validator signs two claims, commitment 1 (the LtHash16 root, D-129) and
commitment 2 (the tree root, D-202), and votes for each; a certificate
forms per commitment, and a node whose own root differs from either stops
(as D-127). Vote deduplication becomes per height and commitment. Boundary
claims that prove an epoch change (D-152) stay commitment 1, so D-171's epoch
links are unchanged. Version 3 requires the exchange application; a
key-value genesis at version 3 is refused. New chains default to it when M8
closes (E8.7). Version 2 chains keep signing commitment 1 alone, and a vote
or certificate under a commitment a chain does not certify is refused.

Built in E8.3 with three choices (2026-11-24):

- A commitment 2 claim is encoded as commitment 1's: whether it carries the
  next set's hash depends on the height alone, so at a boundary both claims
  name the next set. No claim encoding changes.
- Nodes keep commitment 2 certificates in their own table beside commitment
  1's, with the same retention; data directories need no migration.
- A version 3 checkpoint offer (D-130) carries the commitment 2 certificate
  at its height after the epoch links; the asker checks it under the same
  set, for the same height and block, and that the tree it rebuilds from the
  snapshot has the certified root, and stores both. A checkpoint without
  both is not offered. `/certificate/{height}?commitment=2` serves it, and
  `/status` reports `tree_certified`.

## Consequences

- Good: no running chain changes; a version 3 chain is a new chain.
- Good: checkpoint sync and epoch links keep working on the commitment they
  already check.
- Bad: two state signatures per validator per certified height: twice the
  certificate traffic every ten heights.
- Bad: one more protocol version for decoders, tests and vectors to cover.

## Confirmation

Accepted with E8.3. The certifier keeps one slot per height and commitment:
votes for both commitments from one validator do not conflict, a tree root
that differs is divergence while commitment 1 agrees, and a version 2 chain
refuses commitment 2 (`consensus/tests/certify`). A version 3 cluster
certifies, stores and serves both roots, keeps them across a restart, and a
validator far behind syncs a checkpoint carrying both, whose tree root every
store replays to, and a follower handed valid commitment 2 certificates over
another root stops while commitment 1 agrees (`node/tests/version3`); the checkpoint check refuses a
missing tree certificate, one for another height, block or commitment, a
root the restored tree lacks, and one on a version 2 chain. In the
simulator a node whose tree root is off finds divergence under commitment 2
only, and a Byzantine validator signing wrong tree roots is outvoted with no
honest node diverging (`sim/tests/exchange`). The version 3 wire types match
the independent Python reference (`testkit/tests/vectors_v3`), and CI runs
the devnet scenario on version 3, SIGKILL and set change included, checking
the commitment 2 certificates and the boundary's on every node. Version 2
chains are unchanged: their vectors, tests and devnet run pass as before.
