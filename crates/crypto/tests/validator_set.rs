use sagittarius_crypto::{
    Blake3IdScheme, CachedVerifier, Ed25519Signer, Ed25519Verifier, validate_public_key,
    validator_set_hash,
};
use sagittarius_types::{
    BlockId, CertError, CertVerifier, CertificateProof, ChainId, Digest, EpochNumber,
    ProtocolContext, QuorumCertificate, Round, SignatureBytes, SignerBitmap, Statement,
    ValidatorEntry, ValidatorIdScheme, ValidatorSet, ValidatorSetError, VoteStatement, VotingPower,
};

fn entries(powers: &[u64]) -> Vec<ValidatorEntry> {
    let mut entries: Vec<_> = powers
        .iter()
        .zip(1u8..)
        .map(|(&power, seed)| {
            let public_key = Ed25519Signer::from_seed([seed; 32]).public_key();
            validate_public_key(&public_key).unwrap();
            ValidatorEntry {
                id: Blake3IdScheme.validator_id(&public_key),
                public_key,
                voting_power: VotingPower::new(power),
            }
        })
        .collect();
    entries.sort_by_key(|e| e.id);
    entries
}

#[test]
fn genesis_set_from_real_keys() {
    let set =
        ValidatorSet::try_new(EpochNumber::ZERO, entries(&[1, 1, 1, 1]), &Blake3IdScheme).unwrap();
    assert_eq!(set.quorum(), 3);
    assert_eq!(set.weak_quorum(), 2);
}

#[test]
fn id_must_match_key_under_blake3_scheme() {
    let mut forged = entries(&[1, 1, 1, 1]);
    let stolen_key = forged[1].public_key;
    forged[0].public_key = stolen_key;
    assert_eq!(
        ValidatorSet::try_new(EpochNumber::ZERO, forged, &Blake3IdScheme),
        Err(ValidatorSetError::IdMismatch { index: 0 })
    );
}

#[test]
fn set_hash_commits_to_weights() {
    let a =
        ValidatorSet::try_new(EpochNumber::ZERO, entries(&[1, 1, 1, 1]), &Blake3IdScheme).unwrap();
    let b =
        ValidatorSet::try_new(EpochNumber::ZERO, entries(&[1, 1, 1, 2]), &Blake3IdScheme).unwrap();
    assert_ne!(validator_set_hash(&a), validator_set_hash(&b));
    assert_eq!(validator_set_hash(&a), validator_set_hash(&a.clone()));
}

/// D-141: a certificate's signatures are checked as one batch, and a bad
/// one is named by the lowest signer index, as one-by-one checks would.
#[test]
fn certificates_check_their_signatures_as_a_batch() {
    let powers = [1u64; 7];
    let set = ValidatorSet::try_new(EpochNumber::ZERO, entries(&powers), &Blake3IdScheme).unwrap();
    let signers: Vec<Ed25519Signer> = set
        .validators()
        .iter()
        .map(|v| {
            (1u8..=7)
                .map(|seed| Ed25519Signer::from_seed([seed; 32]))
                .find(|s| s.public_key() == *v.public_key())
                .unwrap()
        })
        .collect();
    let context = ProtocolContext::new(ChainId::new(Digest::new([5; 32])), 0);
    let block_id = BlockId::new(Digest::new([6; 32]));
    let statement = VoteStatement {
        context,
        epoch: EpochNumber::ZERO,
        view: Round::new(3),
        block_id,
    };
    let signatures: Vec<SignatureBytes> = signers.iter().map(|s| statement.sign_with(s)).collect();
    let qc = |signatures: Vec<SignatureBytes>| QuorumCertificate {
        epoch: EpochNumber::ZERO,
        view: Round::new(3),
        block_id,
        signers: SignerBitmap::from_indices(0..7, 7).unwrap(),
        proof: CertificateProof::Individual(signatures),
    };
    let genesis = BlockId::new(Digest::new([0; 32]));
    let cached = CachedVerifier::default();
    let plain = Ed25519Verifier;
    let batched = CertVerifier::new(context, &set, genesis, &cached);
    let single = CertVerifier::new(context, &set, genesis, &plain);
    assert!(batched.verify_qc(&qc(signatures.clone())).is_ok());
    assert_eq!(cached.stats().batched, 7);
    assert_eq!(cached.stats().fallbacks, 0);

    let mut bad = signatures.clone();
    bad[5] = signatures[4];
    bad[2] = signatures[1];
    let answer = batched.verify_qc(&qc(bad.clone())).map(|_| ());
    assert_eq!(answer, Err(CertError::BadSignature { index: 2 }));
    assert_eq!(answer, single.verify_qc(&qc(bad)).map(|_| ()));
}
