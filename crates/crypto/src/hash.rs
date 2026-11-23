use sagittarius_types::{
    Digest, Domain, Encode, Hasher, PublicKeyBytes, ValidatorId, ValidatorIdScheme, ValidatorSet,
};

pub fn digest(domain: Domain, bytes: &[u8]) -> Digest {
    let mut hasher = blake3::Hasher::new_derive_key(domain.context());
    hasher.update(bytes);
    Digest::new(*hasher.finalize().as_bytes())
}

/// BLAKE3 in key-derivation mode with the domain's context string.
#[derive(Clone, Copy, Debug, Default)]
pub struct Blake3Hasher;

impl Hasher for Blake3Hasher {
    fn digest(&self, domain: Domain, bytes: &[u8]) -> Digest {
        digest(domain, bytes)
    }

    fn expand(&self, domain: Domain, bytes: &[u8], out: &mut [u8]) {
        let mut hasher = blake3::Hasher::new_derive_key(domain.context());
        hasher.update(bytes);
        hasher.finalize_xof().fill(out);
    }
}

/// `ValidatorId = BLAKE3(ValidatorId domain, public key bytes)`.
#[derive(Clone, Copy, Debug, Default)]
pub struct Blake3IdScheme;

impl ValidatorIdScheme for Blake3IdScheme {
    fn validator_id(&self, key: &PublicKeyBytes) -> ValidatorId {
        ValidatorId::new(digest(Domain::ValidatorId, key.as_bytes()))
    }
}

pub fn validator_set_hash(set: &ValidatorSet) -> Digest {
    digest(Domain::ValidatorSet, &set.to_canonical_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn same_bytes_hash_differently_per_domain() {
        let digests: BTreeSet<_> = Domain::ALL.iter().map(|d| digest(*d, b"x")).collect();
        assert_eq!(digests.len(), Domain::ALL.len());
    }

    /// Expected values were produced independently with the Python `blake3`
    /// package (`derive_key_context` mode).
    #[test]
    fn golden_vectors() {
        assert_eq!(
            digest(Domain::BlockId, b"").to_string(),
            "415f45056242634c78bea109b882a773ad1c6400e54ef121227190bc5ffb838f"
        );
        assert_eq!(
            digest(Domain::VoteSignature, b"sagittarius").to_string(),
            "3104909e504259c3fb634d76772be4dc87396eac526e0e4744f104c69a80eb34"
        );
        assert_eq!(
            Blake3IdScheme
                .validator_id(&PublicKeyBytes::new([7; 32]))
                .to_string(),
            "db7339054160bf7c4dff6c4cd6c2ba44fdf124c0c5afe3b864119a4b66616ed8"
        );
    }
}
