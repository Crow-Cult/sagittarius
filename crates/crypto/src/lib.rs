//! Protocol hash and signature scheme (version 0).
//!
//! - Hashing: BLAKE3 in key-derivation mode, with one fixed context string per
//!   [`Domain`], so a digest from one domain is never valid in another.
//! - Signatures: Ed25519 over the 32-byte domain digest of a canonical statement,
//!   verified with `verify_strict` and rejecting weak keys.
//!
//! [`Blake3Hasher`], [`Ed25519Verifier`], and [`Ed25519Signer`] implement the
//! `sagittarius-types` scheme traits.

pub mod cache;
pub mod ed25519;
pub mod hash;
pub mod leader;

pub use cache::{CacheStats, CachedVerifier};
pub use ed25519::{
    Ed25519Signer, Ed25519Verifier, KeyError, VerifyError, validate_public_key, verify,
};
pub use hash::{Blake3Hasher, Blake3IdScheme, digest, validator_set_hash};
pub use leader::{leader, leader_among};
pub use sagittarius_types::Domain;
