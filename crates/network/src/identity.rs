//! Binding a node's Noise static key to its node identity (D-75, D-170).
//!
//! Each side of a handshake sends its node's Ed25519 key and that key's
//! signature, under the `NetworkIdentity` domain, over
//! `context ‖ noise_static_key`. Noise proves possession of the static key;
//! the signature proves the key's holder chose it for this chain. The key
//! signs nothing else here and never touches the session. Any key may prove
//! an identity: whether it is a validator of some epoch is the node's
//! business, not the transport's (D-170).

use std::fmt;

use sagittarius_crypto::{Blake3IdScheme, Ed25519Verifier};
use sagittarius_types::{
    Domain, Encode, ProtocolContext, PublicKeyBytes, SignatureBytes, Signer, ValidatorId,
    ValidatorIdScheme, Verifier,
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
    /// The key is not usable as an Ed25519 key (D-142).
    BadKey,
    BadSignature,
}

impl fmt::Display for IdentityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Malformed => "malformed identity",
            Self::BadKey => "key is not a usable Ed25519 key",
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

    /// The node this identity proves, its ID derived from the key as
    /// validator IDs are, if the key is usable and the signature covers
    /// `noise_key` for `context`.
    pub fn verify(
        &self,
        context: &ProtocolContext,
        noise_key: &[u8; 32],
    ) -> Result<ValidatorId, IdentityError> {
        Ed25519Verifier
            .check_key(&self.consensus_key)
            .map_err(|_| IdentityError::BadKey)?;
        Ed25519Verifier
            .verify(
                &self.consensus_key,
                Domain::NetworkIdentity,
                &statement(context, noise_key),
                &self.signature,
            )
            .map_err(|_| IdentityError::BadSignature)?;
        Ok(Blake3IdScheme.validator_id(&self.consensus_key))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sagittarius_testkit::TestNetwork;

    #[test]
    fn identities_verify_only_for_their_key_and_chain() {
        let net = TestNetwork::new(&[1, 1, 1, 1]);
        let key = [7u8; 32];
        let id = Identity::sign(net.signer(2), net.context(), &key);
        assert_eq!(Identity::from_bytes(&id.to_bytes()), Ok(id));
        assert_eq!(id.verify(net.context(), &key), Ok(net.id(2)));
        assert_eq!(
            id.verify(net.context(), &[8u8; 32]),
            Err(IdentityError::BadSignature),
            "another Noise key"
        );
        let other = TestNetwork::new(&[1, 1, 1, 2]);
        assert_eq!(
            id.verify(other.context(), &key),
            Err(IdentityError::BadSignature),
            "another chain"
        );
        // D-170: a key outside the set proves its own ID, as a follower.
        let outsider = sagittarius_testkit::signer(99);
        let stranger = Identity::sign(&outsider, net.context(), &key);
        assert_eq!(
            stranger.verify(net.context(), &key),
            Ok(Blake3IdScheme.validator_id(&outsider.public_key()))
        );
        // A key that is not a usable point is refused before its signature.
        let mut bad = stranger;
        bad.consensus_key = PublicKeyBytes::new([0; 32]);
        assert_eq!(bad.verify(net.context(), &key), Err(IdentityError::BadKey));
        assert_eq!(
            Identity::from_bytes(&[0; 95]),
            Err(IdentityError::Malformed)
        );
    }
}
