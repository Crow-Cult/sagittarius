---
id: D-205
title: Nodes serve state proofs of an account and of an order at the newest certified height, as JSON with canonical hex, and epoch links in pages of 16
status: accepted
date: 2026-11-25
deciders: [maintainer]
area: node
kind: code
refines: [D-131, D-171, D-180, D-203, D-204]
supersedes: []
superseded_by: []
enforced_by:
  - node/tests/proofs::proofs_of_an_account_and_its_orders_verify_from_genesis
  - node/tests/proofs::a_client_learns_the_next_set_by_its_link_and_checks_a_later_proof
  - node/tests/proofs::version_2_serves_epoch_links_but_no_proofs
  - node::proofs::tests::versions_keep_the_newest_certified_tree_and_the_pending_above_it
  - node::proofs::tests::epoch_links_come_in_pages
  - node::proofs::tests::proofs_check_the_kept_tree_and_take_the_market_asked
  - web/app/lib/node-proxy.test.ts
---

# D-205: Nodes serve state proofs of an account and of an order at the newest certified height, as JSON with canonical hex, and epoch links in pages of 16

## Context and problem

M8's light client (E8.5) verifies an account's balances, nonce and orders
(D-197) against a commitment 2 root that a quorum signed (D-203), starting
from the genesis set and following epoch links (D-198, D-171). The node must
serve what it checks: proofs against a certified root, the certificate, and
the links. A certificate forms after its height executes, and the node's
tree (D-204) has moved on by then, so a proof cannot come from the tip.

## Options considered

For the shape: an account endpoint (the nonce and every asset's balance)
and an order endpoint (market and order ID, since an order's key includes its
market), or one generic endpoint for a batch of raw element keys. For the
encoding: JSON with decoded values and hex of the canonical
`StateCertificate`, elements and `StateProof`, or a new canonical bundle
type. For the links: pages from a given epoch, or every link to the cap of
1,024 in one answer.

## Decision

Account and order endpoints, JSON with canonical hex, and links in pages
(decided 2026-11-25):

- `GET /proof/account/{id}`: the nonce and a balance for every configured
  asset, each `{key, element, proof}` beside its decoded values; absent ones
  proven absent. `GET /proof/order/{market}/{h.t.a}`: the order, or its
  absence. Both name the height, block, epoch, root and the commitment 2
  certificate's canonical bytes. Values come from the proven elements, not
  from the node's live state.
- The node keeps the tree (a clone, D-204) at each certified height it
  executes or replays at start, until the commitment 2 certificate forms
  there; then it keeps the newest certified one and drops older versions,
  and at most 100 pending. Proofs answer from that version, so they check
  against the certificate they come with. Before version 3 the routes answer
  404, and 503 until a certified tree is held.
- `GET /epochs?from=E`: at most 16 links in order, each the canonical
  `EpochLink` and its validators decoded, and `next` while more remain; 404
  before version 2. Sixteen keeps a page near a megabyte at 128 validators.
- The app's proxy (D-180) allows the three routes and `?commitment=1|2` on
  `/certificate`, as reads, with their parameters checked.

## Consequences

- Good: a client verifies with types the golden vectors already pin; no new
  wire type.
- Good: one round trip proves everything an account screen shows except its
  list of orders, which D-197 leaves unproven.
- Bad: answers trail the tip by up to ten heights and the certificate's
  forming; a node whose certificates stall serves ever older proofs.
- Bad: each kept version holds the nodes changed since; a stall bounds this
  at 100 versions.

## Confirmation

`node/tests/proofs`: on a version 3 cluster, an account's nonce and balances,
three resting orders and an order that never was are checked from the genesis
set as the browser will: certificate signatures, every proof against the
certified root, a changed sibling refused, and every value equal to what the
store replays to at that height; a stranger's account is proven absent; a node
restarted alone, with no quorum to certify anything new, answers from the
tree it rebuilt. Across an epoch boundary a client takes epoch 0's link,
proves epoch 1's set from it, and checks a proof certified in epoch 1 under
that set, which the genesis set does not verify. A version 2 chain serves
links but no proofs. Unit tests cover the kept versions, the pages, an order
in a second market, and a kept tree whose root is not its certificate's (an
error, never an answer). The
proxy's tests forward the new routes and refuse malformed IDs, epochs and
commitments.
