---
id: D-212
title: Wallets sign EIP-712 typed data without a chain ID or one canonical Solana text in either of two envelopes; each agent has its own nonce bound to its approval; at most 8 agents with safe names
status: proposed
date: 2026-11-26
deciders: [maintainer]
area: protocol
kind: code
refines: [D-209, D-61, D-86, D-137, D-142]
supersedes: []
superseded_by: []
enforced_by:
  - review
---

# D-212: Wallets sign EIP-712 typed data without a chain ID or one canonical Solana text in either of two envelopes; each agent has its own nonce bound to its approval; at most 8 agents with safe names

## Context and problem

D-209 has wallets approve agent keys. Specifying it (W4.2) left four
choices that change bytes on the wire or the security model:

1. **The EVM chain ID.** EIP-712's domain may carry one, and MetaMask
   refuses to sign typed data whose domain names another network than the
   one it is set to. Sagittarius is not an EVM chain.
2. **Solana's two ways to sign.** Solana wallets sign either the off-chain
   message envelope (OCMS v1), which is prefixed so it can never be a
   transaction but is not yet in every wallet, or raw bytes through
   `signMessage`, which every wallet offers.
3. **Sequencing agents.** How agent transactions are sequenced when one
   account trades from several browsers.
4. **Bounds and names.** How many agents an account may have, and what a
   name may contain, given that a name is part of the text a Solana wallet
   shows.

## Options considered

1. **The chain ID.**
   - a. Omit `chainId` from the domain. The message names the 32-byte
     Sagittarius chain ID instead.
   - b. Carry the wallet's EVM chain ID in the domain and in the entry, as
     Hyperliquid does.
2. **Solana.**
   - a. Accept both envelopes over one canonical text, the entry naming
     which.
   - b. Accept the off-chain envelope only.
3. **Sequencing.**
   - a. A nonce per agent, its signature also naming the approval it acts
     under.
   - b. The account's one nonce for all agents and the wallet.
4. **Bounds and names.**
   - a. 8 agents, names from a safe alphabet.
   - b. 16 agents, safe names.
   - c. 8 agents, any UTF-8 name.

## Decision

1a, 2a, 3a and 4a, decided 2026-11-26 (W4.2). The full specification is
`docs/orderbook.md`, "Wallet accounts and agents".

- **Ethereum.** The domain is `{name: "Sagittarius", version: "1"}` with no
  `chainId`.
  - The typed message names the Sagittarius chain and the account's next
    nonce.
  - An approval also carries a fixed `notice` stating the agent's scope and
    lifetime, so the wallet shows it.
  - Signatures are recovered with low `s` only.
- **Solana.** One canonical text per action.
  - The entry's `format` byte says whether it was signed inside the
    off-chain message v1 envelope (one signer, the wallet) or as raw UTF-8.
  - The chain rebuilds exactly those bytes and checks Ed25519 under ZIP-215
    (D-137).
- **Agents.**
  - Each agent's record holds its own strictly sequential nonce. Two
    browsers never contend for one nonce, and mempool lanes are per
    (account, agent).
  - An agent transaction's signed preimage includes `approval`, the wallet
    nonce of the approval it acts under. Re-approving a key replaces its
    record with a fresh nonce, and its old transactions cannot be replayed.
- **Bounds and names.**
  - At most 8 unexpired agents per account; expired ones are pruned when the
    account approves another.
  - Names are 1 to 32 bytes of `A-Z a-z 0-9`, space, `.`, `_` and `-`.

## Consequences

- **Good.** Any Ethereum network setting works.
- **Good.** Any Solana wallet works, and wallets with the off-chain envelope
  get its protection.
- **Good.** Trading from two devices needs no coordination.
- **Good.** A name cannot forge a line in the wallet prompt.
- **Bad.** A wallet that insists on a `chainId` in the domain cannot sign. If
  one appears, a version 2 domain with the EVM chain ID can be added.
- **Bad.** Raw-text signatures are not marked as messages by their bytes.
  The text's fixed first line and the chain ID inside it are what keep them
  apart.
- **Bad.** A record per agent, with a nonce, in state and in the tree.

## Confirmation

Proposed until W4 implements it. Then:
- `crates/orderbook/tests/vectors/wallets.txt`, recomputed by the Rust
  tests;
- the refusal tests for a high `s`, another chain, a forged name, another
  approval, an expired agent and an agent's transfer;
- the SDK's vector test.
