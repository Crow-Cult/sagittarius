//! Binding a node's Noise static key to its validator identity (D-75).
//!
//! Each side of a handshake sends its validator's Ed25519 consensus key and
//! that key's signature, under the `NetworkIdentity` domain, over
//! `context ‖ noise_static_key`. Noise proves possession of the static key;
//! the signature proves the validator chose it for this chain. The
//! consensus key signs nothing else here and never touches the session.

use std::fmt;

use sagittarius_crypto::Ed25519Verifier;
use sagittarius_types::{
    Domain, Encode, ProtocolContext, PublicKeyBytes, SignatureBytes, Signer, ValidatorId,
    ValidatorSet, Verifier,
};

/// The Noise prologue: a label and the protocol context, so a node of
/// another chain or protocol version fails the handshake.
pub fn prologue(context: &ProtocolContext) -> Vec<u8> {
    let mut out = b"sagittarius v0 noise".to_vec();
    context.encode(&mut out);
    out
}

/// The bytes the consensus key signs: `context ‖ noise_static_key`.
pub fn statement(context: &ProtocolContext, noise_key: &[u8; 32]) -> Vec<u8> {
    let mut out = context.to_canonical_bytes();
    out.extend_from_slice(noise_key);
    out
}

/// `consensus_key [32] ‖ signature [64]`, the handshake payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identity {
    pub consensus_key: PublicKeyBytes,
    pub signature: SignatureBytes,
}

pub const IDENTITY_BYTES: usize = 96;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdentityError {
    Malformed,
    /// The key is not a member of the validator set.
    NotAValidator,
    BadSignature,
}

impl fmt::Display for IdentityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Malformed => "malformed identity",
            Self::NotAValidator => "key is not in the validator set",
            Self::BadSignature => "identity signature does not verify",
        })
    }
}

impl std::error::Error for IdentityError {}

impl Identity {
    /// Signs `noise_key` for `context` with the validator's consensus key.
    pub fn sign(signer: &dyn Signer, context: &ProtocolContext, noise_key: &[u8; 32]) -> Self {
        Self {
            consensus_key: signer.public_key(),
            signature: signer.sign(Domain::NetworkIdentity, &statement(context, noise_key)),
        }
    }

    pub fn to_bytes(&self) -> [u8; IDENTITY_BYTES] {
        let mut out = [0u8; IDENTITY_BYTES];
        out[..32].copy_from_slice(self.consensus_key.as_bytes());
        out[32..].copy_from_slice(self.signature.as_bytes());
        out
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, IdentityError> {
        if bytes.len() != IDENTITY_BYTES {
            return Err(IdentityError::Malformed);
        }
        let key: [u8; 32] = bytes[..32]
            .try_into()
            .map_err(|_| IdentityError::Malformed)?;
        let sig: [u8; 64] = bytes[32..]
            .try_into()
            .map_err(|_| IdentityError::Malformed)?;
        Ok(Self {
            consensus_key: PublicKeyBytes::new(key),
            signature: SignatureBytes::new(sig),
        })
    }

    /// The validator this identity proves, if the key is a member and the
    /// signature covers `noise_key` for `context`.
    pub fn verify(
        &self,
        context: &ProtocolContext,
        noise_key: &[u8; 32],
        set: &ValidatorSet,
    ) -> Result<ValidatorId, IdentityError> {
        let validator = set
            .validators()
            .iter()
            .find(|v| *v.public_key() == self.consensus_key)
            .ok_or(IdentityError::NotAValidator)?;
        Ed25519Verifier
            .verify(
                &self.consensus_key,
                Domain::NetworkIdentity,
                &statement(context, noise_key),
                &self.signature,
            )
            .map_err(|_| IdentityError::BadSignature)?;
        Ok(validator.id())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sagittarius_testkit::TestNetwork;

    #[test]
    fn identities_verify_only_for_their_key_chain_and_set() {
        let net = TestNetwork::new(&[1, 1, 1, 1]);
        let key = [7u8; 32];
        let id = Identity::sign(net.signer(2), net.context(), &key);
        assert_eq!(Identity::from_bytes(&id.to_bytes()), Ok(id));
        assert_eq!(id.verify(net.context(), &key, net.set()), Ok(net.id(2)));
        assert_eq!(
            id.verify(net.context(), &[8u8; 32], net.set()),
            Err(IdentityError::BadSignature),
            "another Noise key"
        );
        let other = TestNetwork::new(&[1, 1, 1, 2]);
        assert_eq!(
            id.verify(other.context(), &key, net.set()),
            Err(IdentityError::BadSignature),
            "another chain"
        );
        let outsider = sagittarius_testkit::signer(99);
        let stranger = Identity::sign(&outsider, net.context(), &key);
        assert_eq!(
            stranger.verify(net.context(), &key, net.set()),
            Err(IdentityError::NotAValidator)
        );
        assert_eq!(
            Identity::from_bytes(&[0; 95]),
            Err(IdentityError::Malformed)
        );
    }
}
