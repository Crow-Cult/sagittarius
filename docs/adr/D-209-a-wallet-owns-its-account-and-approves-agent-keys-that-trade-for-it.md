---
id: D-209
title: A wallet owns its account and approves browser agent keys that trade for it, for 30 days, never moving funds
status: proposed
date: 2026-11-26
deciders: [maintainer]
area: protocol
kind: code
refines: [D-17, D-116, D-181]
supersedes: []
superseded_by: []
enforced_by:
  - review
---

# D-209: A wallet owns its account and approves browser agent keys that trade for it, for 30 days, never moving funds

## Context and problem

W4 lets traders use an existing Ethereum or Solana wallet instead of a key
made in the browser (D-181). Today a transaction is an Ed25519 signature over
a BLAKE3 digest of `context ‖ sender ‖ nonce ‖ body`, and the account is the
hash of that Ed25519 key (D-17). No mainstream wallet produces that:

- Ethereum wallets sign with secp256k1. MetaMask offers EIP-712 typed data
  and EIP-191 messages, not raw digests.
- Solana wallets sign with Ed25519, but in their own message formats:
  Solana's off-chain message envelope or raw bytes shown to the user.

An order book also cannot ask for a wallet prompt per order or cancel.

## Options considered

1. **The wallet owns the account; it approves agent keys.**
   - The account ID is derived from the wallet's address.
   - The wallet signs, in its own chain's format, an approval of an Ed25519
     agent key made in the browser. The agent then signs orders and cancels
     with no prompts, as Hyperliquid's agent wallets do.
   - Agents never move funds.
   - Needs a new protocol version. The hot path stays Ed25519 batch
     verification.
2. **A key derived from a wallet signature.** As in dYdX v3 and Paradex:
   - the app hashes a signature over a fixed message into an Ed25519 key;
   - no protocol change;
   - but the chain never learns the wallet's address, one phished signature
     yields the key for good, nothing can revoke it, and MPC and
     smart-contract wallets, whose signatures are not deterministic, cannot
     use it;
   - a later bridge could not credit an Ethereum address's account.
3. **The wallet signs every transaction.** A prompt per order, and secp256k1
   recovery on the hot path.

## Decision

Option 1, decided 2026-11-26 (W4.1). Agents trade only, for 30 days, and are
revocable. The specification (W4.2) fixes the encodings. The decisions are:

- **Wallet accounts.** A wallet account's ID is a domain-separated hash of the
  wallet's scheme and address:
  - Ethereum: the 20-byte address;
  - Solana: the 32-byte Ed25519 public key.
  The hash's domain differs from D-17's, so a wallet account never collides
  with a key account. Key accounts stay valid (devnet keys, D-181; the
  faucet; tools).
- **Wallet actions.** A wallet signs, in its chain's own format, only to
  approve or revoke an agent, and later to move funds out (deposits and
  withdrawals, D-210):
  - Ethereum: EIP-712 typed data, verified by secp256k1 recovery.
  - Solana: the off-chain message format, verified as Ed25519 over those
    bytes.
  - Every wallet action names the chain and the account's next nonce, so it
    cannot be replayed on another chain or twice.
- **Agents.**
  - An agent is an Ed25519 key, made and kept in one browser.
  - Its transactions name the account they act for, and are checked against
    the agent's record in state.
  - Agents may place and cancel orders only. A transfer or mint from an
    agent is refused.
  - An approval expires 30 days after the block that commits it, by block
    time (D-138), and the wallet can revoke it at any time.
  - An account holds a bounded number of agents, one per browser and named
    by device.
  - Transactions signed under one approval do not verify under another, so
    re-approving a revoked key cannot revive its old transactions.
- **Provable records.** Agent records are state elements, provable against
  the certified tree (D-202), so the browser can verify which agents an
  account has.
- **Not supported.** Smart-contract wallets (ERC-1271): the chain cannot
  call Ethereum to check them.

## Consequences

- **Good.** One prompt per device per 30 days, then trading without prompts.
- **Good.** A stolen browser key can trade but cannot withdraw, and the
  wallet can cut it off.
- **Good.** The chain knows each account's wallet, which a bridge needs to
  credit deposits.
- **Bad.** A new protocol version. The crypto crate gains secp256k1 and
  Keccak, the first non-Ed25519 signature check in the core crates.
- **Bad.** Two kinds of account coexist (key and wallet), and the screens,
  SDK and reads must handle both.

## Confirmation

Proposed until W4 implements it. Then the records gain their tests:
- the vectors of every new encoding and of both wallet formats;
- the refusals of each forged, replayed, expired, revoked or out-of-scope
  agent transaction;
- the end-to-end test with mocked Ethereum and Solana wallets.
