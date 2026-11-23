---
id: D-192
title: The TypeScript SDK is a hand-written codec over @noble/hashes and @noble/curves, held to the golden vectors
status: accepted
date: 2026-11-23
deciders: [maintainer]
area: web
kind: code
refines: [D-10, D-17, D-113, D-124]
supersedes: []
superseded_by: []
enforced_by:
  - web/sdk/test/vectors.test.ts
  - web/sdk/test/client.test.ts
---

# D-192: The TypeScript SDK is a hand-written codec over @noble/hashes and @noble/curves, held to the golden vectors

## Context and problem

The web app signs orders in the browser (D-181), so it needs the node's
canonical encodings, its domain-separated BLAKE3 digests (D-10) and Ed25519
signatures, the transaction envelope (D-17), the order book's actions
(D-113) and its receipts (D-124), bit for bit. A difference is not a
display bug: a transaction the node cannot verify, or a receipt misread.

## Options considered

1. **A hand-written codec over `@noble/hashes` and `@noble/curves`**:
   audited, dependency-free, pure TypeScript BLAKE3 (with derive-key mode)
   and Ed25519; the same code in browsers, Node and bun.
2. **The Rust crates compiled to WebAssembly**: no drift by construction,
   but a WebAssembly toolchain in the web build, a larger bundle, and the
   web track tied to Rust builds.
3. **WebCrypto Ed25519 and noble BLAKE3**: native signing where available,
   a split stack and a fallback elsewhere.

## Decision

Option 1. `@sagittarius/sdk` depends on exact versions of `@noble/hashes`
and `@noble/curves`. Its codec writes big-endian integers, `Bytes` and
`Vec<T>` with u32 lengths, and options as the node does; its decoders read
exactly, refuse trailing bytes and unknown tags, and bound every length
before reading. `web/sdk/test/vectors.test.ts` rebuilds every client-side
entry of `v0.txt`, `v2.txt` and `orderbook.txt` from the same inputs as
`tools/vectors/gen.py` and decodes it back; every other entry is listed with
the reason a client does not need it, so a new vector fails the test until
it is decided. Amounts, prices, sizes and nonces are `bigint`, never
`number`.

## Consequences

- Good: the browser signs exactly what the node verifies, checked in CI
  against the vectors the Rust tests use; a third implementation of the
  encodings (after the Rust code and `gen.py`) catches spec ambiguity.
- Bad: two codecs to change when an encoding changes; the vector test makes
  forgetting one fail.

## Confirmation

`web/sdk/test/vectors.test.ts`: 13 tests over the 28 vector entries a
client needs, the coverage list for the other 97, and refusals of trailing
bytes, unknown tags and oversized lists. Mutants of the domain strings,
integer byte order, length prefixes, tag orders, field orders and limits are
each caught.
