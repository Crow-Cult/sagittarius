---
id: D-198
title: The browser's light client learns each epoch's validator set from genesis by D-171's epoch links
status: proposed
date: 2026-11-24
deciders: [maintainer]
area: web
kind: intent
refines: [D-171, D-193]
supersedes: []
superseded_by: []
enforced_by:
  - review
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

Accepted by the pull request that builds the light client (M8, E8.5), which
names its tests: links followed across set changes, a forged link and a
certificate signed by a superseded set refused, and the cache resumed.
