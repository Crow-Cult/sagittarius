---
id: D-206
title: A node fetches an epoch link it lacks from its peers, and serves the last certified tree until the newly certified one is held
status: accepted
date: 2026-11-25
deciders: [maintainer]
area: node
kind: code
refines: [D-170, D-171, D-177, D-205]
supersedes: []
superseded_by: []
enforced_by:
  - node/tests/followers::a_set_change_swaps_a_validator_and_a_follower_at_the_boundary
  - storage/tests/epochs::a_boundary_certificate_outlives_retention_as_its_epoch_proof
  - node::proofs::tests::the_served_version_stays_until_the_newly_certified_tree_is_held
  - node::proofs::tests::versions_keep_the_newest_certified_tree_and_the_pending_above_it
  - node::runtime::tests::missing_links_are_asked_for_less_and_less_often
---

# D-206: A node fetches an epoch link it lacks from its peers, and serves the last certified tree until the newly certified one is held

## Context and problem

The light client (E8.5, D-198) found two gaps when it checked every node of
a version 3 devnet across a change of membership.

- **A joiner could lack the link of the epoch it joined at, for good.** A
  node learns a certificate in one of two ways. As a member it gets the
  state votes broadcast to its epoch's validators (D-170). As a follower it
  gets the certificates attached to the committed ranges it fetches
  (D-177). A validator joining at a boundary follows up to that boundary.
  If its range came before the boundary's certificate formed, the
  certificate was not attached. The closing set's votes went to the closing
  set. From the boundary on it validates and fetches no more ranges. So it
  could never serve `/epochs` past that epoch, `/certificate` at the
  boundary, or a checkpoint offer proving it (D-171). This happened in 2 of
  5 devnet runs. The devnet's boundary check looked at the genesis
  validators only, so it survived since E6.5.
- **Proofs could answer 503 on a healthy node.** A commitment 2
  certificate can form from peers' votes before this node executes its
  height. The node then dropped the version it served before holding the
  new one (D-205), so until it executed that height, proofs answered "no
  certified state tree yet". A client asking for an account and then an
  order could get the first and not the second.

## Options considered

For the missing link:

- A node that begins an epoch, or starts, without a closed epoch's link
  asks a peer for the committed range at that boundary, whose answer
  carries the certificate.
- Validators also send their votes at a boundary height to the next set's
  new members.
- Record the gap and have clients fall back to another node.

## Decision

Fetch the missing link (decided 2026-11-25):

- A node looks for the lowest closed epoch whose link it lacks while it
  holds that epoch's boundary block finalized. It looks at start, and 4Δ
  after it begins an epoch, by which time the certificate has normally come
  by votes or a followed range.
- It asks a connected peer for the committed range at the boundary: the
  boundary block and the child proving it, the least a range answers. The
  answer carries the boundary's certificates (D-177), which it takes as a
  follower takes them: verified under the closing epoch's set, for the
  block it finalized there. The first message is unchanged; no wire change.
- A fetch that times out is asked again at once, of another peer. One
  answered without the link is asked again after 8Δ, doubling to 256Δ, so
  a link no peer holds costs little. `link_fetches` counts the fetches.
- A node hands out a boundary's commitment 1 certificate from its epoch's
  proof once certificate retention dropped it (`served_state_cert`). The
  proof is the same bytes, kept for good.
- A node restored from a checkpoint holds no blocks below it and does not
  look there; its offer carried those links (D-171).

For proofs (refining D-205): the node keeps serving the newest certified
version it holds until it holds the tree at the newly certified height.
Versions below that height go. A stall of certificates evicts the oldest
pending versions, never the one served.

## Consequences

- Good: every node that holds a boundary block comes to hold its link, a
  joiner included, so any node can serve a light client from genesis.
- Good: a node's proofs never flap to 503 between two certificates.
- Good: no new message; the fetch reuses the committed range and its
  attached certificates.
- Bad: a joiner may answer `/epochs` with the missing epoch for about 4Δ
  after the boundary, until the fetch.
- Bad: proofs may come from a certificate one interval older while the
  node catches up to the newly certified height.

## Confirmation

- `node/tests/followers::a_set_change_swaps_a_validator_and_a_follower_at_the_boundary`:
  every node, the joiner included, serves epoch 0's link and the boundary
  certificate. The joiner is then stopped and its certificates at the
  boundary and its link forgotten (the storage `faults` hook). On restart
  it fetches the link (`link_fetches` > 0) and serves it again. With the
  fetch disabled, the test fails.
- `storage/tests/epochs::a_boundary_certificate_outlives_retention_as_its_epoch_proof`:
  after retention drops the boundary's certificate it is still served, as
  the epoch's proof; a height that is not a boundary is not.
- `node::proofs` unit tests: a certificate formed before the node executed
  its height leaves the previous version answering, and a stall evicts
  pending versions, never the served one.
- `node::runtime::tests::missing_links_are_asked_for_less_and_less_often`:
  the retry pacing, 8Δ doubling to 256Δ.
- Found, and checked after the fix in five devnet runs out of five, by the
  light client of E8.5 on every node of a version 3 devnet across a change
  of membership.
