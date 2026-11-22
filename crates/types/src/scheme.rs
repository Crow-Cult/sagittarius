//! Hash and signature capabilities, implemented by `sagittarius-crypto`.
//!
//! Every node in a network uses the same implementations, fixed by the protocol
//! version. The traits exist so that verification logic can live next to the
//! types it protects without this crate depending on a cryptography library.

use std::fmt;

use crate::domain::Domain;
use crate::primitives::{Digest, PublicKeyBytes, SignatureBytes};

/// Implementations are cheap to clone (unit structs or shared state), so
/// owners of an epoch's verification keep their own copy (D-165).
pub trait Hasher: Clone {
    fn digest(&self, domain: Domain, bytes: &[u8]) -> Digest;

    /// Fills `out` with the extendable output for `bytes` under `domain`; its
    /// first 32 bytes equal [`Hasher::digest`]. The toy state root's
    /// multiset hash uses 2,048 bytes per element (D-99).
    fn expand(&self, domain: Domain, bytes: &[u8], out: &mut [u8]);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignatureError {
    /// The key cannot be used for verification (malformed or weak).
    InvalidKey,
    BadSignature,
}

impl fmt::Display for SignatureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidKey => write!(f, "invalid public key"),
            Self::BadSignature => write!(f, "signature verification failed"),
        }
    }
}

impl std::error::Error for SignatureError {}

/// One signature check: `signature` by `key` over the digest of `statement`
/// in `domain`.
#[derive(Clone, Copy, Debug)]
pub struct SignatureCheck<'a> {
    pub key: &'a PublicKeyBytes,
    pub domain: Domain,
    pub statement: &'a [u8],
    pub signature: &'a SignatureBytes,
}

/// Verifies a signature over the digest of `statement` in `domain`.
/// Cheap to clone, like [`Hasher`].
pub trait Verifier: Clone {
    fn verify(
        &self,
        key: &PublicKeyBytes,
        domain: Domain,
        statement: &[u8],
        signature: &SignatureBytes,
    ) -> Result<(), SignatureError>;

    /// Whether `key` may join a validator set (D-142, D-163): usable for
    /// verification and in its canonical encoding. Genesis and set changes
    /// apply the same rule.
    fn check_key(&self, key: &PublicKeyBytes) -> Result<(), SignatureError>;

    /// Checks every item, answering for each exactly what
    /// [`Verifier::verify`] answers (D-137). Implementations may check them
    /// together; this default checks them one by one.
    fn verify_batch(&self, checks: &[SignatureCheck<'_>]) -> Vec<Result<(), SignatureError>> {
        checks
            .iter()
            .map(|c| self.verify(c.key, c.domain, c.statement, c.signature))
            .collect()
    }
}

/// Signs the digest of `statement` in `domain`.
///
/// This is the raw capability. Consensus signs votes, timeouts, and proposals
/// only through the durable-intent path (M2), never by calling this directly.
pub trait Signer {
    fn public_key(&self) -> PublicKeyBytes;

    fn sign(&self, domain: Domain, statement: &[u8]) -> SignatureBytes;
}
