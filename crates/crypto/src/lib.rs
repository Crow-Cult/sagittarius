//! Protocol hash and signature scheme (version 0).
//!
//! - Hashing: BLAKE3 in key-derivation mode, with one fixed context string per
//!   [`Domain`], so a digest from one domain is never valid in another.
//! - Signatures: Ed25519 over the 32-byte domain digest of a canonical statement,
//!   valid under ZIP-215 (D-137), with small-order keys refused; checked one
//!   at a time or in batches that give the same answers ([`batch`]).
//!
//! - Wallets of other chains (W4, D-213): Keccak-256, secp256k1 recovery of
//!   Ethereum addresses with low `s`, and Ed25519 over a Solana wallet's
//!   message bytes ([`wallet`]).
//!
//! [`Blake3Hasher`], [`Ed25519Verifier`], [`Ed25519Signer`] and
//! [`WalletChecks`] implement the `sagittarius-types` scheme traits.

// D-185: no float arithmetic in core crates (tests may use it).
#![cfg_attr(not(test), deny(clippy::float_arithmetic))]

pub mod batch;
pub mod cache;
pub mod ed25519;
pub mod hash;
pub mod leader;
pub mod wallet;

pub use cache::{CacheStats, CachedVerifier};
pub use ed25519::{
    Ed25519Signer, Ed25519Verifier, KeyError, VerifyError, validate_public_key, verify,
};
pub use hash::{Blake3Hasher, Blake3IdScheme, digest, validator_set_hash};
pub use leader::{leader, leader_among};
pub use sagittarius_types::Domain;
pub use wallet::WalletChecks;
