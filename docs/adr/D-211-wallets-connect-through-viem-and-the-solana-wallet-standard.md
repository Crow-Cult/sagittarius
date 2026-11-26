---
id: D-211
title: Wallets connect through viem (EIP-6963 injected wallets) and the Solana Wallet Standard, pinned, with no connect kit or hosted service
status: proposed
date: 2026-11-26
deciders: [maintainer]
area: web
kind: intent
refines: [D-181]
supersedes: []
superseded_by: []
enforced_by:
  - review
---

# D-211: Wallets connect through viem (EIP-6963 injected wallets) and the Solana Wallet Standard, pinned, with no connect kit or hosted service

## Context and problem

The web app has to find wallets in the browser and ask them to sign D-209's
approvals. Libraries that do this run in the page, beside the trader's agent
key, so their supply chain is part of the trust base. In December 2023 a
compromised release of the Ledger Connect Kit drained wallets on many sites
within hours.

## Options considered

1. **viem and the Wallet Standard.**
   - Ethereum: viem for EIP-712 typed data, with injected wallets discovered
     through EIP-6963.
   - Solana: the Wallet Standard packages (`@solana/kit` and
     `@solana/wallet-standard-*`), which find Phantom, Solflare and others
     and offer off-chain message signing.
   - No connect kit and no hosted relay; versions pinned.
2. **wagmi, RainbowKit and the Solana wallet adapter.** Ready-made modals
   and WalletConnect for mobile, but many more dependencies and a hosted
   relay project.
3. **A hosted kit (Privy, Dynamic, Reown).** One SDK, embedded wallets and
   email logins, but keys or relays held by a vendor.

## Decision

Option 1, decided 2026-11-26 (W4.1).

- **Pinned and reviewed.** Exact versions, a lockfile, and a review of each
  package before it is added, as for the SDK's `@noble` libraries.
- **Mobile later.** WalletConnect may be added later as its own decision.
- **The SDK stays wallet-free.** The SDK builds the typed data and the
  messages to sign, and checks the signatures. Wallet discovery lives in the
  app only.

## Consequences

- **Good.** The smallest code in the page that can reach a wallet.
- **Good.** No third party can see or block a trader's connection.
- **Bad.** A connect dialog of our own to build.
- **Bad.** Mobile wallets reach the app only through their in-app browsers
  until WalletConnect is added.

## Confirmation

Proposed until W4's app epic adds the packages. Then: the bundle check, the
dependency review notes, and the end-to-end tests with mocked wallets.
