---
id: D-215
title: The app reaches wallets through EIP-1193, EIP-6963 and the Wallet Standard directly; agent keys are non-extractable WebCrypto keys; Solana approvals sign raw text unless the trader asks for the envelope
status: accepted
date: 2026-11-27
deciders: [maintainer]
area: web
kind: code
refines: [D-181, D-211, D-212]
supersedes: []
superseded_by: []
enforced_by:
  - web/app/lib/wallets/ethereum.test.ts
  - web/app/lib/wallets/solana.test.ts
  - web/app/lib/agent-key.test.ts
  - web/app/components/wallet/connect-panel.test.tsx
  - web/e2e/tests/wallets.spec.ts
  - web/app/scripts/check-bundle.ts
---

# D-215: The app reaches wallets through EIP-1193, EIP-6963 and the Wallet Standard directly; agent keys are non-extractable WebCrypto keys; Solana approvals sign raw text unless the trader asks for the envelope

## Context and problem

W4.7 connects the app to wallets (D-209). D-211 chose viem for Ethereum and
`@solana/kit` with the Wallet Standard packages for Solana, so that the
smallest code in the page can reach a wallet. W4.6 then put everything those
libraries would do for us into the SDK: the typed data, its digest, the
Solana text and its envelope, and checking every signature. Three choices
were left:

1. **The libraries.** viem is 30 MB unpacked and brings `ox`, `ws`,
   `abitype`, BIP-32 and BIP-39 code, and a second copy of noble 1.x beside
   the SDK's 2.x. `@solana/kit` is 4 MB of RPC and transaction code the app
   would never call.
2. **Where a browser keeps its agent key.** The agent trades for the wallet
   for 30 days without a prompt (D-212). Anything that can read it can trade
   with it elsewhere until it expires or is revoked.
3. **Which Solana format to sign.** The node accepts the canonical text raw
   or in the off-chain message envelope (D-212). The envelope starts with
   `0xff`, so a wallet that doesn't parse it shows hex. Ledger's Solana app
   needs the envelope.

## Options considered

1. Libraries:
   - a. **The standards directly.** EIP-6963 events to discover injected
     Ethereum wallets, and EIP-1193 calls (`eth_requestAccounts`,
     `eth_signTypedData_v4`), in about a hundred lines. For Solana,
     `@wallet-standard/app` only: one 48 KB package with one dependency of
     its own, `@wallet-standard/base`, which has none.
   - b. **viem and `@solana/kit`,** as D-211 named them.
   - c. **viem only,** with the Wallet Standard directly.
2. Agent keys:
   - a. **A non-extractable WebCrypto key.** An Ed25519 `CryptoKey` made
     with `extractable: false` and kept in IndexedDB. Script in the page can
     ask it to sign while the page is compromised, but can never copy it
     out. Signatures are the same as noble's (RFC 8032 is deterministic).
   - b. **The raw seed in IndexedDB,** as the devnet key (D-181).
   - c. **The raw seed, encrypted under a wallet signature:** one more
     prompt each visit, which defeats D-209's goal.
3. Solana:
   - a. **Raw text, the envelope on request.** Every wallet shows the
     notice; an option in the approve dialog switches to the envelope.
   - b. **The envelope first, raw text if the wallet refuses.**
   - c. **Raw text only.**

## Decision

1a, 2a and 3a, decided 2026-11-27 (W4.7). D-211's choice stands: no
connect kit, no hosted relay, pinned versions, an SDK free of wallets. This
record replaces its package list with the standards those packages
implement.

- **Ethereum.** The app listens for `eip6963:announceProvider` and asks
  with `eip6963:requestProvider`. It connects with `eth_requestAccounts`,
  and signs `walletTypedData` from the SDK with `eth_signTypedData_v4`,
  integers as decimal strings. It recovers the signer with the SDK before
  sending anything: a wallet that signed for another address, or signed
  something else, is caught in the browser.
- **Solana.** `getWallets()` from `@wallet-standard/app` lists wallets with
  `standard:connect` and `solana:signMessage`. The app checks each
  signature with the SDK, as it does for Ethereum.
- **Agent keys.**
  - One per wallet account per browser: a non-extractable Ed25519
    `CryptoKey`, kept in IndexedDB under the wallet account's ID. Its
    public key is exported; the private key cannot be.
  - The SDK signs agent transactions through an asynchronous signer, so
    the key never has to be bytes.
  - A browser without Ed25519 in WebCrypto can't hold an agent key. It
    says so, and the devnet key (D-181) remains.
- **Approving and revoking.**
  - The app approves a new agent when it has none, or when the record on
    chain is not this browser's, is expired, or is about to expire (within
    a day).
  - It trades only after the approval's receipt says `approved`.
  - Each of the account's agents is listed with its name and expiry, with
    the verified mark when the light client proves its record (D-197), and
    can be revoked with one more signature.
  - With 8 live agents (D-212), the app asks the trader to revoke one
    first.
- **Solana format.** Raw text by default. "Signing with a Ledger?" in the
  approve and revoke dialogs switches to the off-chain envelope.
- **The faucet** mints to the wallet account (D-210), as it does to a
  devnet key's account.
- **Reviewed before adding** (2026-11-27), as D-211 asks:
  - `@wallet-standard/app` 1.1.1 and `@wallet-standard/base` 1.1.1,
    Apache-2.0, published 2026-06-03, pinned exactly. No install scripts.
    `app` is 163 lines of JavaScript: a registry, one listener for
    `wallet-standard:register-wallet`, one `wallet-standard:app-ready`
    event. `base` is types and 36 lines.
  - `@noble/curves` and `@noble/hashes` 2.4.0, the SDK's versions, as
    development dependencies of the app and the end-to-end suite: the test
    wallets sign with them. They never reach the page's bundle.

## Consequences

- **Good.** One small package added to the page. The bundle check refuses
  viem, ox and `@solana/kit` in the client.
- **Good.** An injected script can't take the agent key away: it can trade
  only while the page is open and compromised.
- **Good.** Every Solana wallet shows the notice as text.
- **Bad.** Our own code speaks EIP-1193 and EIP-6963. Quirks of particular
  wallets are ours to handle; the end-to-end tests pin the standard
  behaviour with mocked wallets.
- **Bad.** Losing the browser's IndexedDB loses the agent key. Approving a
  new one costs one signature, and the old one can be revoked from any
  browser.
- **Bad.** Ledger users have to tick an option.

## Confirmation

- **`web/app/lib/wallets/ethereum.test.ts`:** discovery by EIP-6963, the
  typed data sent to the wallet, `v` normalized, and a signature for another
  address or other data refused before sending.
- **`web/app/lib/wallets/solana.test.ts`:** Wallet Standard wallets with
  the features listed and others ignored, raw text and the envelope, a
  forged signature refused.
- **`web/app/lib/agent-key.test.ts`:** the key is not extractable, is kept
  per wallet account, and signs as the SDK verifies.
- **`web/app/components/wallet/connect-panel.test.tsx`:** connect, approve,
  the agents list, revoke, the limit of 8.
- **`web/e2e/tests/wallets.spec.ts`,** against a devnet, once with an
  EIP-1193 wallet and once with a Wallet Standard wallet, each backed by a
  test key and counting what it would ask the trader:
  - connect (one prompt) and approve (one more);
  - the agent listed by every node and marked verified;
  - fund, then trade with no prompt, after a reload too; every node holds
    the orders as the wallet account's;
  - reconnect and revoke (the Solana one in the Ledger format); every node
    drops the agent, and the app stops trading until it is approved again.
- **`web/app/scripts/check-bundle.ts`:** no viem, ox or `@solana/kit` in
  the client.
