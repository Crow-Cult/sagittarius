---
id: D-203
title: Protocol version 3 certifies commitment version 2 beside version 1 at every certified height
status: proposed
date: 2026-11-24
deciders: [maintainer]
area: protocol
kind: code
refines: [D-127, D-154, D-202]
supersedes: []
superseded_by: []
enforced_by:
  - review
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
key-value genesis at version 3 is refused. Genesis accepts version 3 once
E8.3 builds it; new chains default to it when M8 closes (E8.7). Version 2
chains keep signing commitment 1 alone.

## Consequences

- Good: no running chain changes; a version 3 chain is a new chain.
- Good: checkpoint sync and epoch links keep working on the commitment they
  already check.
- Bad: two state signatures per validator per certified height: twice the
  certificate traffic every ten heights.
- Bad: one more protocol version for decoders, tests and vectors to cover.

## Confirmation

Proposed until the pull request that builds it (M8, E8.3) accepts it and
names its tests: a version 3 chain certifying both commitments in the
simulator and on the devnet, a node stopping on a commitment 2 mismatch, a
validator signing a wrong commitment 2 root caught, and a version 2 chain
unchanged.
