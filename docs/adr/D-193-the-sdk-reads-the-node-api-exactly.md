---
id: D-193
title: The SDK's NodeClient reads the node's JSON with exact integers and receipts from their canonical bytes
status: accepted
date: 2026-11-23
deciders: [maintainer]
area: web
kind: code
refines: [D-192, D-124, D-131]
supersedes: []
superseded_by: []
enforced_by:
  - web/sdk/test/client.test.ts
---

# D-193: The SDK's NodeClient reads the node's JSON with exact integers and receipts from their canonical bytes

## Context and problem

The node's HTTP API writes amounts, prices, sizes, nonces and heights as
JSON numbers of up to 2^64 - 1. `JSON.parse` turns every number into a
double, exact only up to 2^53 - 1: a balance or a price above that would be
silently wrong in the browser. Transaction lookups return a receipt both as
JSON fields and as its canonical bytes (`bytes`). The web screens (W1.4)
need typed reads with the stamp every order-book read carries (D-131).

## Options considered

1. **A small JSON reader in the SDK** that reads integer literals as
   `bigint` and other numbers as `number`, and a typed client over it;
   receipts decoded from their canonical bytes with `decodeReceipt` (D-192).
2. **`JSON.parse` with a reviver**: the value reaches the reviver already
   rounded; the source-text extension that would avoid this is not in every
   engine the app targets.
3. **Change the node to write large numbers as strings**: a breaking change
   to an API that devnet scripts and operators use.

## Decision

Option 1. `web/sdk/src/json.ts` parses JSON with every integer as a
`bigint`; `web/sdk/src/client.ts` (`NodeClient`) calls the D-180 paths at a
base URL (the proxy, `/api/node`, or a node for tools), checks the shape of
each answer, and returns SDK types: amounts, prices, sizes, nonces and
heights as `bigint`, IDs and counts that must fit a u32 as `number`
(refused if larger), order-book reads with their `height`, `stateRoot` and
`certified`. A committed transaction's receipt is `decodeReceipt` of its
`bytes`, the same bytes every node agrees on, not its JSON rendering. A
404 for an order that does not rest, or a transaction the node does not
know, is an answer (`undefined`, `unknown`), not an error; other failures
are `NodeApiError` with the node's message and status. `contextOfGenesis`
gives a chain's signing context from its genesis bytes.

## Consequences

- Good: no amount is ever rounded; receipts are read exactly as the chain
  committed them; screens get typed, stamped data.
- Bad: a hand-written JSON reader to keep correct (its tests cover literals,
  escapes, nesting, depth and malformed input); the client follows the
  node's JSON field names by hand.

## Confirmation

`web/sdk/test/client.test.ts`: integers beyond 2^53 exact, malformed JSON
refused, contexts from the version 0, 1 and 2 genesis vectors, every client
call against answers shaped as `crates/node/src/api.rs` writes them, errors
and wrong shapes refused. `web/app/scripts/devnet-smoke.ts` uses it against
a devnet.
