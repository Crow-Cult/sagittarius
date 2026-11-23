---
id: D-181
title: Devnet keys are made and kept in the browser, and a rate-limited faucet in the app's server funds them
status: proposed
date: 2026-11-23
deciders: [maintainer]
area: web
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - review
---

# D-181: Devnet keys are made and kept in the browser, and a rate-limited faucet in the app's server funds them

## Context and problem

A trader on the devnet needs a key to sign orders and assets to trade. Keys
must never leave the browser; the genesis faucet key (D-116) can mint, so
it must never reach a browser. One of the three "Unresolved choices" of the
decision log. Decided in W1.1 (2026-11-23); `proposed` until the pull request that builds it, which accepts it and names its tests (D-187).

## Options considered

1. **A key made in the browser** with the SDK (`generateSecretKey`), kept in
   IndexedDB, exportable as an encrypted file; **a faucet route** in the
   app's server holding the faucet key, rate limited.
2. **A non-extractable WebCrypto key.** Safer against a script reading it,
   but it cannot be backed up or moved, and support differs by browser.
3. **A separate faucet service** instead of a route: cleaner separation, one
   more process on the devnet.

## Decision

Option 1. The browser makes an Ed25519 key with `@sagittarius/sdk`, stores it
in IndexedDB, and offers an export encrypted with a passphrase; nothing sends
it anywhere. The faucet is a route handler in `web/app` that holds the
genesis faucet key from server-side configuration (never in client code or
the bundle) and mints fixed devnet amounts to an account, at most once per
account and a few times per address per hour. This is a devnet arrangement:
a production chain would have neither a faucet nor keys in browser storage.

## Consequences

- Good: no wallet to install; keys stay with the user; the faucet key stays
  on the server.
- Bad: a key in IndexedDB is as safe as the page and the browser profile;
  clearing site data loses it unless exported.

## Confirmation

The pull request that builds it (W1.5) names its tests: the faucet key never
appears in the client bundle, the limits hold, and an exported key imports.
