---
id: D-181
title: Devnet keys are made and kept in the browser, and a rate-limited faucet in the app's server funds them
status: accepted
date: 2026-11-23
deciders: [maintainer]
area: web
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - web/sdk/test/keyfile.test.ts
  - web/app/lib/faucet.test.ts
  - web/app/scripts/check-bundle.ts
---

# D-181: Devnet keys are made and kept in the browser, and a rate-limited faucet in the app's server funds them

## Context and problem

A trader on the devnet needs a key to sign orders and assets to trade. Keys
must never leave the browser; the genesis faucet key (D-116) can mint, so
it must never reach a browser. One of the three "Unresolved choices" of the
decision log. Decided in W1.1 (2026-11-23) and built in W1.5, which accepted
it (D-187).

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

As built (W1.5):

- **Storage.** The 32-byte seed sits in IndexedDB (database `sagittarius`,
  store `keys`) in the clear: encrypting it under a key the same page holds
  would protect nothing. One key per browser profile.
- **Export file.** Versioned JSON, `format: "sagittarius-key"`: PBKDF2-SHA256
  with 600,000 iterations and a 16-byte salt derives an AES-256-GCM key; the
  seed is sealed with a 12-byte IV and the public key as additional data, so
  a file cannot be relabelled. Import refuses a passphrase under 8
  characters, fewer than 100,000 iterations, and a file whose seed is not
  the key it names.
- **Faucet.** `POST /api/faucet` with `{"account": "<64 hex>"}` mints, in one
  transaction, 1 BTC, 100,000 USDC and 1,000 of every other asset. The key
  comes from `SAGITTARIUS_FAUCET_KEY_FILE` (a hex seed, as the node's key
  files); without it the route answers 503. Limits: once per account per
  day, 5 per address per hour, 30 per minute in all, refused with 429 and
  `Retry-After`. Mints are serialized and count the faucet's nonce locally;
  a refusal re-reads the nonce and tries once more, and a failed mint
  frees the account to ask again.

## Consequences

- Good: no wallet to install; keys stay with the user; the faucet key stays
  on the server.
- Bad: a key in IndexedDB is as safe as the page and the browser profile;
  clearing site data loses it unless exported.

## Confirmation

`web/sdk/test/keyfile.test.ts`: an exported key imports; a wrong
passphrase, a relabelled or edited file, too few iterations and a file
holding another key than it names are refused. `web/app/lib/faucet.test.ts`
(against a stand-in node): the amounts, the signature and nonce, serialized
mints with one nonce read, the retry, the three limits and account
validation. `web/app/scripts/check-bundle.ts`, in CI after the build: no
file under `.next/static` carries the faucet's code (a client component that
imports `lib/faucet` builds without complaint; this check is what refuses
it). Run in a browser against a four-validator devnet: create, fund, export,
wrong and right passphrase on import (2026-11-23).
