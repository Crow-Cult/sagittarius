//! Ed25519 under ZIP-215 (D-137): signatures from ed25519-dalek, checks by
//! the Zcash Foundation's reference (`ed25519-zebra`), which accepts exactly
//! the signatures its batch equation accepts. Small-order public keys are
//! refused by a separate check.

use std::fmt;

use curve25519_dalek::edwards::{CompressedEdwardsY, EdwardsPoint};
use ed25519_dalek::{Signer as _, SigningKey};
use ed25519_zebra::{Signature, VerificationKey};
use sagittarius_types::{
    Domain, PublicKeyBytes, SignatureBytes, SignatureCheck, SignatureError, Signer, Verifier,
};

use crate::batch;
use crate::hash::digest;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyError {
    /// Not a valid compressed Edwards point.
    Malformed,
    /// Small-order point; signatures under it prove nothing.
    Weak,
    /// A non-canonical encoding of a point (D-142): accepted in signature
    /// checks, as ZIP-215 requires, but not as a validator's key, so one
    /// point cannot be registered under two IDs.
    NonCanonical,
}

impl fmt::Display for KeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Malformed => write!(f, "malformed Ed25519 public key"),
            Self::Weak => write!(f, "weak (small-order) Ed25519 public key"),
            Self::NonCanonical => write!(f, "non-canonically encoded Ed25519 public key"),
        }
    }
}

impl std::error::Error for KeyError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerifyError {
    Key(KeyError),
    BadSignature,
}

impl fmt::Display for VerifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Key(e) => e.fmt(f),
            Self::BadSignature => write!(f, "signature verification failed"),
        }
    }
}

impl std::error::Error for VerifyError {}

impl From<VerifyError> for SignatureError {
    fn from(error: VerifyError) -> Self {
        match error {
            VerifyError::Key(_) => Self::InvalidKey,
            VerifyError::BadSignature => Self::BadSignature,
        }
    }
}

/// ZIP-215 Ed25519 verification over BLAKE3 domain digests (D-137).
#[derive(Clone, Copy, Debug, Default)]
pub struct Ed25519Verifier;

impl Verifier for Ed25519Verifier {
    fn verify(
        &self,
        key: &PublicKeyBytes,
        domain: Domain,
        statement: &[u8],
        signature: &SignatureBytes,
    ) -> Result<(), SignatureError> {
        verify(key, domain, statement, signature).map_err(SignatureError::from)
    }

    fn check_key(&self, key: &PublicKeyBytes) -> Result<(), SignatureError> {
        validate_public_key(key).map_err(|_| SignatureError::InvalidKey)
    }

    fn verify_batch(&self, checks: &[SignatureCheck<'_>]) -> Vec<Result<(), SignatureError>> {
        let items: Vec<batch::Item> = checks
            .iter()
            .map(|c| batch::Item {
                key: parse_key(c.key),
                digest: *digest(c.domain, c.statement).as_bytes(),
                signature: *c.signature.as_bytes(),
            })
            .collect();
        batch::verify(&items)
            .results
            .into_iter()
            .map(|r| r.map_err(SignatureError::from))
            .collect()
    }
}

/// A public key ready for checks: its point, for batch equations, and the
/// reference's key, for single checks.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Key {
    pub(crate) bytes: [u8; 32],
    pub(crate) point: EdwardsPoint,
    pub(crate) reference: VerificationKey,
}

/// Checks a key for registration in a validator set: a valid key for
/// signature checks, in its canonical encoding (D-142).
pub fn validate_public_key(key: &PublicKeyBytes) -> Result<(), KeyError> {
    let parsed = parse_key(key)?;
    if parsed.point.compress().to_bytes() != parsed.bytes {
        return Err(KeyError::NonCanonical);
    }
    Ok(())
}

/// Any encoding of a curve point, canonical or not, as ZIP-215 requires,
/// except points of small order, under which signatures prove nothing.
pub(crate) fn parse_key(key: &PublicKeyBytes) -> Result<Key, KeyError> {
    let bytes = *key.as_bytes();
    let point = CompressedEdwardsY(bytes)
        .decompress()
        .ok_or(KeyError::Malformed)?;
    if point.is_small_order() {
        return Err(KeyError::Weak);
    }
    let reference = VerificationKey::try_from(bytes).map_err(|_| KeyError::Malformed)?;
    Ok(Key {
        bytes,
        point,
        reference,
    })
}

/// The single ZIP-215 check of `signature` on a 32-byte digest.
pub(crate) fn verify_digest(
    key: &Key,
    digest: &[u8; 32],
    signature: &[u8; 64],
) -> Result<(), VerifyError> {
    verify_message_bytes(key, digest, signature)
}

/// The single ZIP-215 check of `signature` on any message: a digest, or the
/// bytes a Solana wallet signed (D-212).
pub(crate) fn verify_message_bytes(
    key: &Key,
    message: &[u8],
    signature: &[u8; 64],
) -> Result<(), VerifyError> {
    key.reference
        .verify(&Signature::from_bytes(signature), message)
        .map_err(|_| VerifyError::BadSignature)
}

pub fn verify(
    key: &PublicKeyBytes,
    domain: Domain,
    statement: &[u8],
    signature: &SignatureBytes,
) -> Result<(), VerifyError> {
    let key = parse_key(key).map_err(VerifyError::Key)?;
    verify_digest(
        &key,
        digest(domain, statement).as_bytes(),
        signature.as_bytes(),
    )
}

/// In-process Ed25519 signing key.
///
/// Intended for simulation and tests. Production validators sign through the
/// durable-intent path with separately managed keys.
pub struct Ed25519Signer {
    key: SigningKey,
}

impl Ed25519Signer {
    pub fn from_seed(seed: [u8; 32]) -> Self {
        Self {
            key: SigningKey::from_bytes(&seed),
        }
    }

    pub fn public_key(&self) -> PublicKeyBytes {
        PublicKeyBytes::new(self.key.verifying_key().to_bytes())
    }

    pub fn sign(&self, domain: Domain, statement: &[u8]) -> SignatureBytes {
        let digest = digest(domain, statement);
        SignatureBytes::new(self.key.sign(digest.as_bytes()).to_bytes())
    }
}

impl Signer for Ed25519Signer {
    fn public_key(&self) -> PublicKeyBytes {
        Ed25519Signer::public_key(self)
    }

    fn sign(&self, domain: Domain, statement: &[u8]) -> SignatureBytes {
        Ed25519Signer::sign(self, domain, statement)
    }
}

impl fmt::Debug for Ed25519Signer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Ed25519Signer")
            .field("public_key", &self.public_key())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signer(byte: u8) -> Ed25519Signer {
        Ed25519Signer::from_seed([byte; 32])
    }

    #[test]
    fn signs_and_verifies() {
        let s = signer(1);
        let sig = s.sign(Domain::VoteSignature, b"statement");
        assert_eq!(
            verify(&s.public_key(), Domain::VoteSignature, b"statement", &sig),
            Ok(())
        );
    }

    #[test]
    fn signature_does_not_transfer_across_domains() {
        let s = signer(1);
        let sig = s.sign(Domain::VoteSignature, b"statement");
        assert_eq!(
            verify(
                &s.public_key(),
                Domain::TimeoutSignature,
                b"statement",
                &sig
            ),
            Err(VerifyError::BadSignature)
        );
    }

    #[test]
    fn rejects_wrong_key_and_tampered_statement() {
        let sig = signer(1).sign(Domain::VoteSignature, b"statement");
        assert_eq!(
            verify(
                &signer(2).public_key(),
                Domain::VoteSignature,
                b"statement",
                &sig
            ),
            Err(VerifyError::BadSignature)
        );
        assert_eq!(
            verify(
                &signer(1).public_key(),
                Domain::VoteSignature,
                b"statemenT",
                &sig
            ),
            Err(VerifyError::BadSignature)
        );
    }

    #[test]
    fn rejects_weak_and_malformed_keys() {
        // Compressed encoding of the identity point, which has order 1.
        let mut identity = [0u8; 32];
        identity[0] = 1;
        assert_eq!(
            validate_public_key(&PublicKeyBytes::new(identity)),
            Err(KeyError::Weak)
        );

        // y = 2 is not on the curve.
        let mut off_curve = [0u8; 32];
        off_curve[0] = 2;
        assert_eq!(
            validate_public_key(&PublicKeyBytes::new(off_curve)),
            Err(KeyError::Malformed)
        );
    }

    #[test]
    fn signing_is_deterministic() {
        let s = signer(3);
        assert_eq!(
            s.sign(Domain::ProposalSignature, b"block"),
            s.sign(Domain::ProposalSignature, b"block")
        );
    }
}
