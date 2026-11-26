---
id: D-213
title: Wallet signatures are checked by k256 (secp256k1 recovery, low s) and sha3 (Keccak-256) behind a WalletVerifier trait apart from Verifier
status: accepted
date: 2026-11-26
deciders: [maintainer]
area: crypto
kind: code
refines: [D-27, D-137, D-212]
supersedes: []
superseded_by: []
enforced_by:
  - crypto/tests/wallets::ethereum_approvals_and_revocations_recover_the_wallets_address
  - crypto/tests/wallets::eip712s_published_example_recovers_its_signer_and_refuses_its_twins
  - crypto/tests/wallets::solana_signatures_verify_over_the_envelope_or_the_raw_text_as_named
  - scripts/check_core_deps.py
---

# D-213: Wallet signatures are checked by k256 (secp256k1 recovery, low s) and sha3 (Keccak-256) behind a WalletVerifier trait apart from Verifier

## Context and problem

D-212 has the exchange check two new kinds of signature:

- an Ethereum wallet's secp256k1 signature over an EIP-712 digest, whose
  key is recovered and compared with an address, which needs Keccak-256;
- a Solana wallet's Ed25519 signature over the exact bytes it signed, not
  over a BLAKE3 domain digest.

`sagittarius-crypto` is a core crate: deterministic, with no I/O or
randomness linked in (D-185). Execution reaches cryptography only through
traits in `sagittarius-types` (D-27).

## Options considered

1. **The library.**
   - a. `k256` 0.14 with `sha3` 0.12: RustCrypto, pure Rust, the family
     of the `sha2` and `curve25519-dalek` code already in the crate.
   - b. `secp256k1` 0.33: bindings to libsecp256k1, Bitcoin Core's C
     library, with C sources and a C build step in a core crate.
   - c. `k256` 0.13 with `sha3` 0.10: the previous generation, on the same
     `digest` 0.10 as our `sha2`.
2. **The interface.**
   - a. A new `WalletVerifier` trait.
   - b. Three more methods on `Verifier`, which every implementation, mock
     and cache wrapper, consensus's included, would have to grow.

## Decision

1a and 2a, decided 2026-11-26 (W4.3).

- **The trait.** `sagittarius-types` gains `WalletVerifier`:
  - `keccak256`;
  - `recover_ethereum(digest, r ‖ s ‖ v)`: `v` 27 or 28, `r` and `s` in
    `[1, n − 1]`, `s ≤ n / 2`, else `BadSignature`;
  - `verify_message(key, message, signature)`: Ed25519 under ZIP-215 over
    the message itself, small-order keys refused as `InvalidKey`.
- **The implementation.** `sagittarius-crypto::WalletChecks` implements the
  trait with `k256` (`default-features = false`, `ecdsa`; never `std`, which
  would link `getrandom`) and `sha3`'s `Keccak256`. Only recovery runs on
  chain: nothing signs with secp256k1 there.
- **Untouched.** `Verifier`, which consensus and transactions use, stays as
  it was.

## Consequences

- **Good.** No C code in a core crate.
- **Good.** The new checks reach only the code that needs them.
- **Good.** The low-`s` rule is ours and is tested, not left to a library
  default.
- **Bad.** 27 crates join the lockfile.
- **Bad.** Five crates now appear in two versions (`digest`, `sha2`,
  `block-buffer`, `crypto-common`, `signature`): `k256` 0.14 is on
  RustCrypto's new generation, while `ed25519-dalek` 2 still needs `sha2`
  0.10. `cargo deny` warns and does not fail. The duplicates go when
  `ed25519-dalek` moves to the new generation.

## Confirmation

- **`crypto/tests/wallets` recomputes the Ethereum and Solana parts of
  `crates/orderbook/tests/vectors/wallets.txt`:**
  - each wallet action recovers or verifies;
  - each forgery fails;
  - Keccak rebuilds the EIP-712 domain separator;
  - the envelope is rebuilt byte for byte.
- **EIP-712's published Mail example** recovers its signer. Its high-`s`
  twin, every other `v`, and a zero or out-of-range `r` or `s` are refused.
- **`scripts/check_core_deps.py`**: no I/O or randomness crate reaches
  `sagittarius-crypto`.
