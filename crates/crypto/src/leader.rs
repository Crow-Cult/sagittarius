use sagittarius_types::{Digest, Domain, Encode, Round, Validator, ValidatorSet};

use crate::hash::digest;

/// Stake-weighted leader for `view` in `set`'s epoch.
///
/// `set_hash` must be [`crate::validator_set_hash`] of `set`; it is passed in so
/// callers hash the set once per epoch rather than once per view.
///
/// # Panics
///
/// Never: the sampled point is reduced below the set's total power.
pub fn leader<'a>(set: &'a ValidatorSet, set_hash: &Digest, view: Round) -> &'a Validator {
    let mut preimage = Vec::with_capacity(Digest::LEN + 16);
    set_hash.encode(&mut preimage);
    set.epoch().encode(&mut preimage);
    view.encode(&mut preimage);
    let point = reduce(
        &digest(Domain::LeaderElection, &preimage),
        set.total_power(),
    );
    set.validator_at_power(point)
        .expect("a point below total power lies in some validator's interval")
}

/// D-104: the stake-weighted sample for `view` restricted to the validators
/// whose set index is `true` in `eligible`. The same digest as [`leader`],
/// reduced modulo the eligible power and walked over the eligible validators
/// in set order. `None` if no validator is eligible or `eligible` does not
/// have one entry per validator.
pub fn leader_among<'a>(
    set: &'a ValidatorSet,
    set_hash: &Digest,
    view: Round,
    eligible: &[bool],
) -> Option<&'a Validator> {
    let validators = set.validators();
    if eligible.len() != validators.len() {
        return None;
    }
    let power: u128 = validators
        .iter()
        .zip(eligible)
        .filter(|(_, e)| **e)
        .map(|(v, _)| u128::from(v.voting_power().get()))
        .sum();
    if power == 0 {
        return None;
    }
    let mut preimage = Vec::with_capacity(Digest::LEN + 16);
    set_hash.encode(&mut preimage);
    set.epoch().encode(&mut preimage);
    view.encode(&mut preimage);
    let mut point = reduce(&digest(Domain::LeaderElection, &preimage), power);
    for (validator, _) in validators.iter().zip(eligible).filter(|(_, e)| **e) {
        let weight = u128::from(validator.voting_power().get());
        if point < weight {
            return Some(validator);
        }
        point -= weight;
    }
    None
}

/// The digest as a 256-bit big-endian integer, reduced modulo `modulus`.
///
/// `modulus` is at most `MAX_VALIDATORS · u64::MAX < 2^71`, so the running
/// remainder times 256 stays below `2^79` and cannot overflow.
fn reduce(digest: &Digest, modulus: u128) -> u128 {
    digest
        .as_bytes()
        .iter()
        .fold(0u128, |r, &byte| (r * 256 + u128::from(byte)) % modulus)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Blake3IdScheme, Ed25519Signer, validator_set_hash};
    use sagittarius_types::{EpochNumber, ValidatorEntry, ValidatorIdScheme, VotingPower};

    fn validator_set(powers: &[u64]) -> ValidatorSet {
        validator_set_in(EpochNumber::ZERO, powers)
    }

    fn validator_set_in(epoch: EpochNumber, powers: &[u64]) -> ValidatorSet {
        let mut entries: Vec<_> = powers
            .iter()
            .zip(1u8..)
            .map(|(&power, seed)| {
                let public_key = Ed25519Signer::from_seed([seed; 32]).public_key();
                ValidatorEntry {
                    id: Blake3IdScheme.validator_id(&public_key),
                    public_key,
                    voting_power: VotingPower::new(power),
                }
            })
            .collect();
        entries.sort_by_key(|e| e.id);
        ValidatorSet::try_new(epoch, entries, &Blake3IdScheme).unwrap()
    }

    #[test]
    fn leader_among_everyone_is_the_d13_leader_and_respects_the_mask() {
        for powers in [
            vec![1u64, 1, 1, 1],
            vec![1, 2, 3, 4],
            vec![5, 1, 1, 1, 1, 1, 9],
        ] {
            let set = validator_set(&powers);
            let hash = validator_set_hash(&set);
            let all = vec![true; set.len()];
            for v in 0..200 {
                let view = Round::new(v);
                assert_eq!(
                    leader_among(&set, &hash, view, &all).map(Validator::id),
                    Some(leader(&set, &hash, view).id())
                );
                let mut mask = all.clone();
                mask[usize::try_from(v).unwrap() % set.len()] = false;
                let chosen = leader_among(&set, &hash, view, &mask).unwrap();
                assert!(mask[set.index_of(&chosen.id()).unwrap()]);
            }
            assert!(leader_among(&set, &hash, Round::new(1), &vec![false; set.len()]).is_none());
            assert!(leader_among(&set, &hash, Round::new(1), &[true]).is_none());
        }
    }

    #[test]
    fn reduce_matches_u128_arithmetic_when_high_bytes_are_zero() {
        let mut bytes = [0u8; 32];
        bytes[16..].copy_from_slice(&0x0123_4567_89ab_cdef_0011_2233_4455_6677_u128.to_be_bytes());
        let low = u128::from_be_bytes(bytes[16..].try_into().unwrap());
        for modulus in [
            1,
            2,
            3,
            7,
            100,
            u128::from(u64::MAX),
            128 * u128::from(u64::MAX),
        ] {
            assert_eq!(reduce(&Digest::new(bytes), modulus), low % modulus);
        }
    }

    #[test]
    fn reduce_handles_largest_modulus_without_overflow() {
        let modulus = 128 * u128::from(u64::MAX);
        assert!(reduce(&Digest::new([0xff; 32]), modulus) < modulus);
    }

    #[test]
    fn single_validator_always_leads() {
        let set = validator_set(&[5]);
        let hash = validator_set_hash(&set);
        for view in 0..100 {
            assert_eq!(leader(&set, &hash, Round::new(view)), &set.validators()[0]);
        }
    }

    #[test]
    fn schedule_is_deterministic_and_depends_on_set_hash() {
        let set = validator_set(&[1, 1, 1, 1]);
        let hash = validator_set_hash(&set);
        let schedule = |h: &Digest| -> Vec<_> {
            (0..64)
                .map(|v| leader(&set, h, Round::new(v)).id())
                .collect()
        };
        assert_eq!(schedule(&hash), schedule(&hash));
        assert_ne!(schedule(&hash), schedule(&Digest::new([0; 32])));
    }

    /// The epoch is part of the sampled digest: the same validators, at the
    /// same views, are scheduled differently in another epoch (M6), for the
    /// D-13 leader and for the sample among a subset.
    #[test]
    fn schedule_depends_on_the_epoch() {
        let zero = validator_set(&[1, 2, 3, 4]);
        let one = validator_set_in(EpochNumber::new(1), &[1, 2, 3, 4]);
        let hash = validator_set_hash(&zero);
        let schedule = |set: &ValidatorSet| -> Vec<_> {
            (0..64)
                .map(|v| leader(set, &hash, Round::new(v)).id())
                .collect()
        };
        assert_ne!(schedule(&zero), schedule(&one));
        let some = [true, true, false, true];
        let among = |set: &ValidatorSet| -> Vec<_> {
            (0..64)
                .map(|v| leader_among(set, &hash, Round::new(v), &some).map(Validator::id))
                .collect()
        };
        assert_ne!(among(&zero), among(&one));
    }

    #[test]
    fn frequency_tracks_voting_power() {
        let set = validator_set(&[10, 20, 30, 40]);
        let hash = validator_set_hash(&set);
        let views = 20_000u32;
        let mut counts = vec![0u32; set.len()];
        for view in 0..u64::from(views) {
            let id = leader(&set, &hash, Round::new(view)).id();
            counts[set.index_of(&id).unwrap()] += 1;
        }
        for (validator, count) in set.validators().iter().zip(counts) {
            let power = u32::try_from(validator.voting_power().get()).unwrap();
            let expected = f64::from(views) * f64::from(power) / 100.0;
            let deviation = (f64::from(count) - expected).abs() / expected;
            assert!(
                deviation < 0.05,
                "power {}: {count} vs {expected}",
                validator.voting_power()
            );
        }
    }
}
