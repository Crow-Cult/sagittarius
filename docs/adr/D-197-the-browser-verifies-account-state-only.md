---
id: D-197
title: The browser verifies account state (balances, nonce, its own orders) against commitment version 2; the book, the tape and receipts stay the node's word
status: accepted
date: 2026-11-24
deciders: [maintainer]
area: execution
kind: code
refines: [D-136, D-129]
supersedes: []
superseded_by: []
enforced_by:
  - web/e2e/tests/verify.spec.ts
  - web/app/lib/verification.test.ts
  - web/sdk/test/vectors.test.ts
  - node/tests/proofs::proofs_of_an_account_and_its_orders_verify_from_genesis
---

# D-197: The browser verifies account state (balances, nonce, its own orders) against commitment version 2; the book, the tape and receipts stay the node's word

## Context and problem

M8 closes the trust gap W1 left: the browser keeps its own key but takes every
balance, order and fill on the word of the node behind the app's proxy
(D-180). Validators already certify a state root every ten heights (D-127,
D-128), but commitment version 1 is an LtHash16 multiset hash (D-129), which
cannot prove one entry. D-136 decided commitment version 2, a binary sparse
Merkle tree over `BLAKE3(key)`, to be built when a proof API is scheduled.
A tree over hashed keys proves one entry, or its absence, but not that a set
is complete: not the whole book, not every order of an account. Receipts and
fills are not state elements (`crates/orderbook/src/element.rs`), and no
header or certificate commits to them.

## Options considered

1. **Account state.** Balances, the nonce, an asset's supply and each order
   by its ID, proven against a certified version 2 root. No consensus or
   header change beyond the version 2 statement.
2. **Account state plus receipts.** Also certify a receipts commitment keyed
   by transaction ID with each state statement, so outcomes and fills of the
   trader's own transactions are proven. A new certified commitment, its
   storage and its evidence.
3. **Everything.** An ordered tree or range proofs for the book, and an
   accumulator over the fill log, so every screen is proven. The largest
   change; book proofs grow with the book.

## Decision

Option 1. M8 builds D-136's tree over the four state elements and the browser
verifies, for its own account, the balance of each asset, the nonce and each
resting order the account names by ID. The book, the trade tape and
transaction receipts stay the node's word, and the screens say so. A trade's
outcome is still checked through the balances it leaves.

## Consequences

- Good: no change to consensus, headers or the vote rule; the TLA+ model is
  untouched.
- Good: the values a trader acts on, what they own and what they have
  resting, are proven.
- Bad: a node can still misreport the book, the tape or a receipt; only a
  later commitment (option 2 or 3) closes that.
- Bad: the account's list of orders is not proven complete: a node can hide
  an order, though not invent or alter one.

## Confirmation

Accepted by the pull requests that build it (M8, E8.4 to E8.6):

- Proofs of each element kind and of absence against the golden vectors:
  `crates/orderbook/tests/vectors/commitment_v2.txt`, checked by the
  independent Python generator, the node (`node/tests/proofs`) and the SDK
  (`web/sdk/test/vectors.test.ts`).
- A node lies about a balance and the browser refuses it:
  `web/e2e/tests/verify.spec.ts`. The app's node inflates the trader's USDC
  balance in its live answers; the light client compares what it showed at
  a certified height with that height's proof, marks the balance refused,
  says the node lied, and pauses signing.
- The rules that compare them: `web/app/lib/verification.test.ts`.
- The book, the trade tape and receipts are labelled as the node's word on
  the screens (`web/app/components/verify/verify.test.tsx`).
