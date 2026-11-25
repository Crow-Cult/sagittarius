---
id: D-199
title: The screens show the node's latest state at once, marked unverified, and mark each value verified when a certificate covers it
status: accepted
date: 2026-11-24
deciders: [maintainer]
area: web
kind: code
refines: [D-128, D-131, D-182]
supersedes: []
superseded_by: []
enforced_by:
  - web/app/lib/verification.test.ts
  - web/app/components/verify/verify.test.tsx
  - web/app/components/wallet/account-panel.test.tsx
  - web/app/components/trade/my-orders.test.tsx
  - web/app/components/trade/order-form.test.tsx
  - web/e2e/tests/verify.spec.ts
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

How it is built (E8.6, decided 2026-11-25):

- **Snapshots by height.** The browser keeps the node's live answers by the
  height they name (the newest 128). When a proof at h verifies, it is
  compared with what the node showed for exactly h: a nonce, a balance
  (available or in orders), a balance of an asset the chain does not have,
  or a listed order that h's root does not hold, or holds otherwise, is a
  lie. An order missing from the list is not: a page is not the whole list
  (D-197). A value is marked verified at h while it equals the proven one,
  whichever answer is newer, and unverified once it differs, until the next
  certificate. A proof that fails refuses its values. Because the node
  keeps only its newest certified tree (D-205), an answer for a certified
  height is followed by a proof request every 100 ms for up to 2 s, while
  that height can still be proven.
- **Pause, confirm to go on.** A caught lie shows a banner naming it; the
  order form, cancels and the faucet are disabled and the wallet signs
  nothing until the trader confirms, in two steps, that they continue. The
  confirmation lasts for the page and covers that value: the same value
  refused again a certificate later does not pause again; another does.
- **A liar proxy in the end-to-end suite.** A small server between the
  app's server and one validator (`web/e2e/liar.ts`) forwards everything and,
  when a test asks, inflates one account's balance in its live answers; the
  app and the node ship nothing for it. The suite's devnet runs protocol
  version 3 so proofs exist.
- **Everything shown, each certificate.** Each time the certified height
  advances, the account is proven and so is every order the screens list
  (the oldest 50) up to the proven height.

## Consequences

- Good: trading stays as fast as today; verification follows within about
  ten heights.
- Good: a lie is caught at the next certified height at the latest, and
  shown.
- Bad: for a few seconds a value is the node's word; the mark says so, and
  the trader decides.

## Confirmation

Accepted by the pull request that builds the screens' marks (M8, E8.6):

- The three marks in component tests: `components/verify/verify.test.tsx`
  (each mark and its words; the banner's two-step confirmation), the
  account panel (balances and the nonce unverified, verified at a height,
  refused; the faucet disabled while paused), the orders (each order's
  mark; cancel disabled while paused), the order form (nothing sent while
  paused, and why).
- The rules: `web/app/lib/verification.test.ts` (marks, the lie rule at
  exactly the proven height, orders, the kept answers, the pause).
- In the end-to-end suite, `web/e2e/tests/verify.spec.ts`: a funded balance
  shown unverified, then verified; the app's node then lies about it, and
  the balance is refused, the banner says the node lied, the screen passes
  axe, the order form will not send until the trader confirms, and sends
  after.
