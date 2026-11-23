//! Non-cryptographic stand-ins for the scheme traits, for unit tests of the
//! generic verification logic. Real-key tests live in `sagittarius-testkit`.

use crate::context::ProtocolContext;
use crate::domain::Domain;
use crate::primitives::{
    ChainId, Digest, EpochNumber, PublicKeyBytes, SignatureBytes, ValidatorId, VotingPower,
};
use crate::scheme::{Hasher, SignatureError, Signer, Verifier};
use crate::validator::{ValidatorEntry, ValidatorIdScheme, ValidatorSet};

fn fnv(seed: u64, parts: &[&[u8]]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325_u64 ^ seed;
    for part in parts {
        for &b in *part {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        h ^= 0xff;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn fake_digest(parts: &[&[u8]]) -> [u8; 32] {
    let mut out = [0u8; 32];
    for (i, chunk) in out.chunks_mut(8).enumerate() {
        chunk.copy_from_slice(&fnv(i as u64, parts).to_be_bytes());
    }
    out
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct FakeHasher;

impl Hasher for FakeHasher {
    fn digest(&self, domain: Domain, bytes: &[u8]) -> Digest {
        Digest::new(fake_digest(&[domain.context().as_bytes(), bytes]))
    }

    fn expand(&self, domain: Domain, bytes: &[u8], out: &mut [u8]) {
        for (i, chunk) in out.chunks_mut(32).enumerate() {
            let block = if i == 0 {
                fake_digest(&[domain.context().as_bytes(), bytes])
            } else {
                fake_digest(&[domain.context().as_bytes(), bytes, &i.to_be_bytes()])
            };
            chunk.copy_from_slice(&block[..chunk.len()]);
        }
    }
}

impl ValidatorIdScheme for FakeHasher {
    fn validator_id(&self, key: &PublicKeyBytes) -> ValidatorId {
        ValidatorId::new(self.digest(Domain::ValidatorId, key.as_bytes()))
    }
}

/// Signature = key ‖ first half of a keyed digest of the domain digest.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FakeScheme;

pub(crate) struct FakeSigner {
    key: PublicKeyBytes,
}

fn tag(key: &PublicKeyBytes, domain: Domain, statement: &[u8]) -> [u8; 32] {
    let digest = FakeHasher.digest(domain, statement);
    fake_digest(&[b"sig", key.as_bytes(), digest.as_bytes()])
}

impl FakeScheme {
    pub(crate) fn signer(seed: u8) -> FakeSigner {
        FakeSigner {
            key: PublicKeyBytes::new([seed; 32]),
        }
    }
}

impl Signer for FakeSigner {
    fn public_key(&self) -> PublicKeyBytes {
        self.key
    }

    fn sign(&self, domain: Domain, statement: &[u8]) -> SignatureBytes {
        let mut sig = [0u8; 64];
        sig[..32].copy_from_slice(self.key.as_bytes());
        sig[32..].copy_from_slice(&tag(&self.key, domain, statement));
        SignatureBytes::new(sig)
    }
}

impl Verifier for FakeScheme {
    fn check_key(&self, _key: &PublicKeyBytes) -> Result<(), SignatureError> {
        Ok(())
    }

    fn verify(
        &self,
        key: &PublicKeyBytes,
        domain: Domain,
        statement: &[u8],
        signature: &SignatureBytes,
    ) -> Result<(), SignatureError> {
        let sig = signature.as_bytes();
        if sig[..32] == key.as_bytes()[..] && sig[32..] == tag(key, domain, statement) {
            Ok(())
        } else {
            Err(SignatureError::BadSignature)
        }
    }
}

pub(crate) fn context(byte: u8) -> ProtocolContext {
    ProtocolContext::new(ChainId::new(Digest::new([byte; 32])), 0)
}

/// Epoch-zero set with the given powers; `signers[i]` signs for index `i`.
pub(crate) fn fake_set(powers: &[u64]) -> (ValidatorSet, Vec<FakeSigner>) {
    let mut members: Vec<(ValidatorEntry, u8)> = powers
        .iter()
        .zip(1u8..)
        .map(|(&power, seed)| {
            let key = PublicKeyBytes::new([seed; 32]);
            let entry = ValidatorEntry {
                id: FakeHasher.validator_id(&key),
                public_key: key,
                voting_power: VotingPower::new(power),
            };
            (entry, seed)
        })
        .collect();
    members.sort_by_key(|(entry, _)| entry.id);
    let signers = members
        .iter()
        .map(|&(_, seed)| FakeScheme::signer(seed))
        .collect();
    let entries = members.into_iter().map(|(entry, _)| entry).collect();
    let set = ValidatorSet::try_new(EpochNumber::ZERO, entries, &FakeHasher).unwrap();
    (set, signers)
}
