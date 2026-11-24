---
id: D-199
title: The screens show the node's latest state at once, marked unverified, and mark each value verified when a certificate covers it
status: proposed
date: 2026-11-24
deciders: [maintainer]
area: web
kind: intent
refines: [D-128, D-131, D-182]
supersedes: []
superseded_by: []
enforced_by:
  - review
---

# D-199: The screens show the node's latest state at once, marked unverified, and mark each value verified when a certificate covers it

## Context and problem

Proofs (D-197) are against certified roots, and only every tenth height is
certified (D-128), after a quorum of state signatures. The screens poll every
half second (D-182) and already show each view's height and the highest
certified height (D-131). Waiting for a certificate before showing a value
makes the trading screens lag; certifying every height multiplies the state
signatures and certificate traffic by ten.

## Options considered

1. **Live first, then verified.** Show the node's latest values at once,
   marked unverified, and mark each value verified, with its height, when a
   certificate covers it.
2. **Verified only.** Show only proven values, up to ten heights old.
3. **Certify every height.** Keep proofs always fresh at ten times the
   certificate cost.

## Decision

Option 1, with `CERTIFY_EVERY` unchanged at 10. Each verifiable value
(D-197) carries one of three marks: unverified (the node's latest word),
verified at a height, or refused. A value whose proof fails, or whose
certified value contradicts what the node showed for that height, marks the
node as lying: the screens say so, and the wallet stops signing against its
answers until the trader confirms.

## Consequences

- Good: trading stays as fast as today; verification follows within about
  ten heights.
- Good: a lie is caught at the next certified height at the latest, and
  shown.
- Bad: for a few seconds a value is the node's word; the mark says so, and
  the trader decides.

## Confirmation

Accepted by the pull request that builds the screens' marks (M8, E8.6),
which names its tests: the three marks in component tests, and in the
end-to-end suite a balance shown unverified, then verified, and a lying
node's value refused.
