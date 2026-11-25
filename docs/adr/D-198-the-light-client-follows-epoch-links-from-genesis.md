---
id: D-198
title: The browser's light client learns each epoch's validator set from genesis by D-171's epoch links
status: accepted
date: 2026-11-24
deciders: [maintainer]
area: web
kind: code
refines: [D-171, D-193]
supersedes: []
superseded_by: []
enforced_by:
  - web/sdk/test/light.test.ts
  - web/sdk/test/vectors.test.ts
  - web/app/lib/chain-route.test.ts
  - scripts/devnet.py
---

# D-198: The browser's light client learns each epoch's validator set from genesis by D-171's epoch links

## Context and problem

A state certificate (D-127) is valid only under the validator set of its
epoch, and the set changes at epoch boundaries (D-173). To check a
certificate the browser must know that set without trusting the node that
serves the certificate. Nodes outside the set already solve this for
checkpoint sync: D-171's epoch links carry, per epoch, the boundary state
certificate and the next set, checked in order from a set the node holds.

## Options considered

1. **From genesis.** Start from the genesis set, served with the chain
   context, and follow the epoch links in order, caching what was checked.
   Trusts only genesis.
2. **From a trusted checkpoint.** Pin a recent epoch's set in the app build or
   on first visit and follow links from there. A faster first load; trusts
   whoever supplied the checkpoint.

## Decision

Option 1. The app's server serves the genesis validator set with the chain
context (`/api/chain`, D-195). The SDK's light client follows D-171's epoch
links from it, checks each boundary certificate under the set it already
holds, and keeps the verified sets in IndexedDB, so a returning browser
fetches only the links after its newest epoch. A link that does not verify
is refused, and so is the node that served it.

How it is built (E8.5, decided 2026-11-25):

- **Genesis bytes.** `/api/chain` serves the genesis configuration's
  canonical bytes beside the chain ID and version. The client parses the
  genesis set and the epoch length from them and refuses them unless they
  hash to the chain ID it expects, so the server cannot swap the set
  without changing the chain.
- **A cache interface, IndexedDB by hand.** `SetCache` loads and saves the
  verified sets (the canonical bytes of each epoch's entries, keyed by chain
  ID); `IndexedDbSetCache` implements it with the raw IndexedDB API (no
  dependency), `MemorySetCache` for tests and servers. A cache whose first
  set is not genesis's, or that does not decode, is ignored.
- **What a link must prove.** Epoch `e`'s link verifies under epoch `e`'s
  set, is commitment 1's certificate at height `(e + 1) · L`, and names the
  hash of the set it carries; the client takes links only in order.
- **What an answer must prove.** A proof's certificate is commitment 2's,
  verifies under the set of the epoch the answer names, and that epoch is
  the one its height falls in, so a superseded set's signatures are
  refused; its height, block and root are the answer's, every entry's key
  is the one asked for, its proof reaches the root, and every value shown
  is the one its element holds.

## Consequences

- Good: the browser trusts genesis and nothing else, the same trust a node
  starting from genesis has.
- Good: no new proof format; the nodes already store and serve every
  boundary certificate (D-171).
- Bad: a first visit to an old chain fetches one link per epoch, up to D-171's
  cap of 1,024 per answer.
- Bad: genesis itself comes from the app's server; a wrong genesis is a wrong
  chain, detected only by its chain ID.

## Confirmation

Accepted by the pull request that builds the light client (M8, E8.5):

- `web/sdk/test/light.test.ts`: on a chain built in the test with its own
  keys, links followed across two set changes a page at a time; a link below
  quorum, signed by the next set, carrying a set it does not name, at
  another boundary, at a height that is not one, under commitment 2, naming
  another epoch, or carrying an ID that is not its key's refused; the cache resumed
  from the newest epoch, and ignored when it is not this chain's or does
  not decode; an account's and an order's proofs verified, present and
  absent, and every lie refused (a value, an element, a hidden balance,
  another key, another root, a flipped sibling, a superseded set's
  certificate, an epoch not synced).
- `web/sdk/test/vectors.test.ts`: the encodings, statements, certificates,
  links, ZIP-215 verdicts and commitment 2 proofs the Rust vectors pin.
- `web/app/lib/chain-route.test.ts`: `/api/chain` serves the genesis bytes
  and the light client opens from them.
- `scripts/devnet.py --protocol-version 3 --light-client`: on every node of
  a devnet, across a change of membership, the light client follows the
  links from genesis and verifies the client's proven nonce and resting
  orders.
