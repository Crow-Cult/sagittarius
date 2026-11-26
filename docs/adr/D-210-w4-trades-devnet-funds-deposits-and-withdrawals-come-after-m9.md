---
id: D-210
title: W4 trades devnet funds in wallet accounts; deposits and withdrawals from other chains are their own milestone after M9
status: proposed
date: 2026-11-26
deciders: [maintainer]
area: orderbook
kind: intent
refines: [D-116, D-181]
supersedes: []
superseded_by: []
enforced_by:
  - review
---

# D-210: W4 trades devnet funds in wallet accounts; deposits and withdrawals from other chains are their own milestone after M9

## Context and problem

Trading "with their assets" means ETH, SOL or USDC leaving Ethereum or
Solana and arriving on Sagittarius. That needs a bridge:

- contracts or programs on each chain holding deposits;
- validators attesting them;
- withdrawals proven with state certificates.

Funds enter today only from genesis and the devnet faucet's `Mint` (D-116).
D-116 says a bridge replaces the faucet later.

## Options considered

1. **Devnet funds in W4; the bridge later.** The faucet funds wallet
   accounts as it funds key accounts. Deposits and withdrawals become their
   own milestone, after M9.
2. **A testnet bridge in W4.** Deposits from Ethereum Sepolia and Solana
   devnet in the same epic. Much larger, and it runs before validators can be
   slashed.
3. **A third-party bridge or messaging protocol** in a later milestone.

## Decision

Option 1, decided 2026-11-26 (W4.1).

- **W4.** The faucet (D-181) mints to wallet accounts as to any account.
- **B1, deposits and withdrawals.** Planned after M9 (accountability).
  - A bridge custodies other people's money: the largest losses in the
    industry were bridges. The validators who attest deposits should be
    slashable for false attestations before it exists.
  - Only the wallet signs a withdrawal, never an agent (D-209).

## Consequences

- **Good.** W4 changes no custody and adds no external contract.
- **Bad.** Until B1, wallet accounts trade devnet funds only.

## Confirmation

Proposed until W4 ships the faucet to wallet accounts. B1 records its own
decisions.
