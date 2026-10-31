use sagittarius_types::{
    Digest, Encode, PublicKeyBytes, ValidatorId, ValidatorIdScheme, ValidatorSet,
};

/// Hash domains. Each context string is part of protocol version 0 and must
/// never change; a new meaning needs a new domain.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Domain {
    ValidatorId,
    ValidatorSet,
    ProtocolConfig,
    BlockId,
    Payload,
    Transaction,
    ProposalSignature,
    VoteSignature,
    TimeoutSignature,
    LeaderElection,
}

impl Domain {
    pub const ALL: [Self; 10] = [
        Self::ValidatorId,
        Self::ValidatorSet,
        Self::ProtocolConfig,
        Self::BlockId,
        Self::Payload,
        Self::Transaction,
        Self::ProposalSignature,
        Self::VoteSignature,
        Self::TimeoutSignature,
        Self::LeaderElection,
    ];

    pub const fn context(self) -> &'static str {
        match self {
            Self::ValidatorId => "sagittarius 2026-10-30 v0 validator-id",
            Self::ValidatorSet => "sagittarius 2026-10-30 v0 validator-set",
            Self::ProtocolConfig => "sagittarius 2026-10-30 v0 protocol-config",
            Self::BlockId => "sagittarius 2026-10-30 v0 block-id",
            Self::Payload => "sagittarius 2026-10-30 v0 payload",
            Self::Transaction => "sagittarius 2026-10-30 v0 transaction",
            Self::ProposalSignature => "sagittarius 2026-10-30 v0 proposal-signature",
            Self::VoteSignature => "sagittarius 2026-10-30 v0 vote-signature",
            Self::TimeoutSignature => "sagittarius 2026-10-30 v0 timeout-signature",
            Self::LeaderElection => "sagittarius 2026-10-30 v0 leader-election",
        }
    }
}

pub fn digest(domain: Domain, bytes: &[u8]) -> Digest {
    let mut hasher = blake3::Hasher::new_derive_key(domain.context());
    hasher.update(bytes);
    Digest::new(*hasher.finalize().as_bytes())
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
    use std::collections::HashSet;

    #[test]
    fn context_strings_are_distinct() {
        let contexts: HashSet<_> = Domain::ALL.iter().map(|d| d.context()).collect();
        assert_eq!(contexts.len(), Domain::ALL.len());
    }

    #[test]
    fn same_bytes_hash_differently_per_domain() {
        let digests: HashSet<_> = Domain::ALL.iter().map(|d| digest(*d, b"x")).collect();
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
