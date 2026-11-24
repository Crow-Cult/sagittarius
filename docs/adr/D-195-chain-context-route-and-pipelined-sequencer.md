---
id: D-195
title: The app serves the chain context, and the browser pipelines its transactions and resends only those that did not run
status: accepted
date: 2026-11-23
deciders: [maintainer]
area: web
kind: code
refines: [D-181, D-193, D-124, D-143]
supersedes: []
superseded_by: []
enforced_by:
  - web/sdk/test/sequencer.test.ts
  - web/sdk/test/units.test.ts
  - web/e2e/tests/restart.spec.ts
---

# D-195: The app serves the chain context, and the browser pipelines its transactions and resends only those that did not run

## Context and problem

W1.5 lets a trader sign orders in the browser. A signature binds the chain
id and protocol version (the signing context, D-193's `contextOfGenesis`),
which the browser does not have. Every transaction carries the next nonce of
its account; the mempool admits a contiguous window per sender, and a
receipt can say a transaction did not run (`stale`, `gapped`) or ran and
used its nonce (`malformed`, an applied body with rejected actions, D-124).
A trader who places three orders in a second should not wait a block for
each, and a resend must never run an order twice.

## Options considered

For the context: an app route reading the chain's `genesis.hex`; a public
environment variable built into the bundle; a node endpoint. For nonces: one
transaction in flight at a time; a pipelined queue that resends what did not
run; a pipelined queue that resends anything without a receipt.

## Decision

**Context.** The app's server reads `SAGITTARIUS_GENESIS` (the chain's
`genesis.hex`) and `GET /api/chain` answers `{chain_id, version}`, or 503
when it is not set. The same build serves any devnet, and the node's API is
unchanged.

**Sequencer** (`web/sdk/src/sequencer.ts`, pure, no I/O or clock). Entries
are queued, then given consecutive nonces from the account's nonce and
submitted together (`take`). A receipt of `stale` or `gapped`, or a refusal
on submission, means the transaction did not run: the entry waits, no new
nonce is given out until nothing is in flight, the nonce is read again, and
waiting entries are re-signed first, in the order they were added, before
anything newer. After three attempts an entry fails. `bad-signature` and
`malformed` are final, never resent. The wallet marks an admitted
transaction `lost` when the node has forgotten it and given no receipt for
20 seconds, and never resends a lost one: it may still execute.

**A lost transaction's nonce is filled** (W1.6, amended 2026-11-24). Left
alone, the next transactions take later nonces and wait behind the gap
until the mempool expires them (D-143), so the account stops trading. The
sequencer sends an empty transaction (a body with no actions, which is
valid and applies with no results) with the lost one's nonce; other
entries skip a nonce a filler holds, also after a resync. Whichever of the
two runs uses the nonce, and what was pipelined behind it goes through. The
filler's outcome settles the lost one: applied means it did not run; a
stale receipt, or a nonce read past it, means its nonce was used first, by
it or by another tab with the same key. A lost filler is replaced, within
the three attempts. The wallet redraws its list whenever a send round ends,
since a resync can settle entries without sending anything.

**Entry.** Prices and sizes are typed in whole units and parsed exactly
(`parsePrice`, `parseSize`); a value that is not a whole number of ticks or
lots is refused with the step it must be a multiple of, never rounded. A
refused action shows its D-124 reason in words.

## Consequences

- Good: several orders go out in one round trip, and an order runs at most
  once: only a receipt that says it did not run causes a resend.
- Good: the sequencer is a plain state machine, tested without a node.
- Good: a forgotten transaction does not wedge the account, and its fate is
  shown once known.
- Bad: each lost transaction costs one more, empty transaction; and "it ran"
  cannot tell it from another tab's transaction with the same nonce.
- Bad: one browser tab is one sequencer; two tabs on one key race for nonces
  and recover through `stale` receipts.

## Confirmation

`web/sdk/test/sequencer.test.ts`: pipelining, resend after `gapped`, `stale`
and refusal only once nothing is in flight, order on resend, the attempt
limit, and final receipts. `web/sdk/test/units.test.ts`: exact parsing and
its refusals. Run in a browser against a four-validator devnet under load:
a resting bid, three pipelined orders, a post-only rejection with its
reason, an IOC fill and a cancel (2026-11-23). 29 deliberate mutants of the
sequencer, the key file, parsing and the faucet are all killed. Filling:
the sequencer tests for a filler that takes the nonce, a stale one, a lost
one replaced three times at most, a refused one, and a filler's nonce kept
through a resync (9 more mutants killed); `web/e2e/tests/restart.spec.ts`
makes a loss certain (two of four validators paused while the app's node
restarts) and checks both outcomes against every node (2026-11-24).
