use sagittarius_crypto::{Blake3IdScheme, Ed25519Signer, validate_public_key, validator_set_hash};
use sagittarius_types::{
    EpochNumber, ValidatorEntry, ValidatorIdScheme, ValidatorSet, ValidatorSetError, VotingPower,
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
    let set = ValidatorSet::try_new(
        EpochNumber::ZERO,
        entries(&[1, 1, 1, 1]),
        &Blake3IdScheme,
        64,
    )
    .unwrap();
    assert_eq!(set.quorum(), 3);
    assert_eq!(set.weak_quorum(), 2);
}

#[test]
fn id_must_match_key_under_blake3_scheme() {
    let mut forged = entries(&[1, 1, 1, 1]);
    let stolen_key = forged[1].public_key;
    forged[0].public_key = stolen_key;
    assert_eq!(
        ValidatorSet::try_new(EpochNumber::ZERO, forged, &Blake3IdScheme, 64),
        Err(ValidatorSetError::IdMismatch { index: 0 })
    );
}

#[test]
fn set_hash_commits_to_weights() {
    let a = ValidatorSet::try_new(
        EpochNumber::ZERO,
        entries(&[1, 1, 1, 1]),
        &Blake3IdScheme,
        64,
    )
    .unwrap();
    let b = ValidatorSet::try_new(
        EpochNumber::ZERO,
        entries(&[1, 1, 1, 2]),
        &Blake3IdScheme,
        64,
    )
    .unwrap();
    assert_ne!(validator_set_hash(&a), validator_set_hash(&b));
    assert_eq!(validator_set_hash(&a), validator_set_hash(&a.clone()));
}
