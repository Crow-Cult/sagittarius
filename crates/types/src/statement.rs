//! Signed statements. Each kind has its own signing domain, so a signature on
//! one kind never verifies as another.

use crate::codec::Encode;
use crate::context::ProtocolContext;
use crate::domain::Domain;
use crate::primitives::{BlockId, EpochNumber, PublicKeyBytes, Round, SignatureBytes};
use crate::scheme::{SignatureError, Signer, Verifier};

pub trait Statement: Encode {
    const DOMAIN: Domain;

    fn sign_with(&self, signer: &impl Signer) -> SignatureBytes {
        signer.sign(Self::DOMAIN, &self.to_canonical_bytes())
    }

    fn verify_with(
        &self,
        verifier: &impl Verifier,
        key: &PublicKeyBytes,
        signature: &SignatureBytes,
    ) -> Result<(), SignatureError> {
        verifier.verify(key, Self::DOMAIN, &self.to_canonical_bytes(), signature)
    }
}

/// `context ‖ epoch ‖ view ‖ block_id`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VoteStatement {
    pub context: ProtocolContext,
    pub epoch: EpochNumber,
    pub view: Round,
    pub block_id: BlockId,
}

/// `context ‖ epoch ‖ view`: every timeout for a view signs the same bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimeoutStatement {
    pub context: ProtocolContext,
    pub epoch: EpochNumber,
    pub view: Round,
}

/// `context ‖ epoch ‖ round ‖ block_id`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProposalStatement {
    pub context: ProtocolContext,
    pub epoch: EpochNumber,
    pub round: Round,
    pub block_id: BlockId,
}

impl Encode for VoteStatement {
    fn encode(&self, out: &mut Vec<u8>) {
        self.context.encode(out);
        self.epoch.encode(out);
        self.view.encode(out);
        self.block_id.encode(out);
    }
}

impl Encode for TimeoutStatement {
    fn encode(&self, out: &mut Vec<u8>) {
        self.context.encode(out);
        self.epoch.encode(out);
        self.view.encode(out);
    }
}

impl Encode for ProposalStatement {
    fn encode(&self, out: &mut Vec<u8>) {
        self.context.encode(out);
        self.epoch.encode(out);
        self.round.encode(out);
        self.block_id.encode(out);
    }
}

impl Statement for VoteStatement {
    const DOMAIN: Domain = Domain::VoteSignature;
}

impl Statement for TimeoutStatement {
    const DOMAIN: Domain = Domain::TimeoutSignature;
}

impl Statement for ProposalStatement {
    const DOMAIN: Domain = Domain::ProposalSignature;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitives::Digest;
    use crate::test_scheme::{FakeScheme, context};

    #[test]
    fn statement_layouts() {
        let block_id = BlockId::new(Digest::new([5; 32]));
        let vote = VoteStatement {
            context: context(1),
            epoch: EpochNumber::new(2),
            view: Round::new(3),
            block_id,
        };
        let bytes = vote.to_canonical_bytes();
        assert_eq!(bytes.len(), 34 + 8 + 8 + 32);
        assert_eq!(&bytes[34..42], &2u64.to_be_bytes());
        assert_eq!(&bytes[42..50], &3u64.to_be_bytes());

        let timeout = TimeoutStatement {
            context: context(1),
            epoch: EpochNumber::new(2),
            view: Round::new(3),
        };
        assert_eq!(timeout.to_canonical_bytes(), bytes[..50]);
    }

    #[test]
    fn vote_and_proposal_with_same_fields_do_not_share_signatures() {
        let signer = FakeScheme::signer(1);
        let (context, epoch, round) = (context(1), EpochNumber::ZERO, Round::new(4));
        let block_id = BlockId::new(Digest::new([5; 32]));
        let vote = VoteStatement {
            context,
            epoch,
            view: round,
            block_id,
        };
        let proposal = ProposalStatement {
            context,
            epoch,
            round,
            block_id,
        };
        assert_eq!(vote.to_canonical_bytes(), proposal.to_canonical_bytes());
        let signature = vote.sign_with(&signer);
        let key = signer.public_key();
        assert_eq!(vote.verify_with(&FakeScheme, &key, &signature), Ok(()));
        assert_eq!(
            proposal.verify_with(&FakeScheme, &key, &signature),
            Err(SignatureError::BadSignature)
        );
    }
}
