//! Batch verification under ZIP-215 (D-137, D-140).
//!
//! A batch passes when, for coefficients `z_i`,
//!
//! ```text
//! [8] ( -(Σ z_i s_i) B + Σ z_i k_i A_i + Σ z_i R_i ) = 0
//! ```
//!
//! the sum of the single ZIP-215 equations `[8]([s_i]B - R_i - [k_i]A_i) = 0`.
//! Every batch of valid signatures passes. A batch with an invalid one
//! passes only if the coefficients cancel its error, which the signer cannot
//! arrange: the coefficients are 128-bit outputs of BLAKE3 over the whole
//! batch, fixed only once every signature in it is. They are the same on
//! every node, so batches are reproducible (the simulator replays them), and
//! the crate stays free of randomness sources.
//!
//! A batch that fails is checked one signature at a time, so its answers
//! are always those of the single check. Batches are split into chunks of
//! [`CHUNK`], which bounds what one bad signature costs its neighbours.

use std::collections::BTreeMap;
use std::iter::once;

use curve25519_dalek::constants::ED25519_BASEPOINT_POINT;
use curve25519_dalek::edwards::{CompressedEdwardsY, EdwardsPoint};
use curve25519_dalek::scalar::Scalar;
use curve25519_dalek::traits::{IsIdentity, VartimeMultiscalarMul};
use sha2::{Digest as _, Sha512};

use crate::ed25519::{Key, KeyError, VerifyError, verify_digest};

/// Signatures checked in one equation. Past about a hundred, a larger batch
/// saves little per signature, and a bad signature sends its whole chunk to
/// single checks.
pub const CHUNK: usize = 128;

/// BLAKE3 key-derivation context for the coefficients. Not part of the
/// protocol: any unpredictable coefficients give the same answers.
const COEFFICIENTS: &str = "sagittarius 2026-11-09 v0 batch-coefficients";

/// One check: a parsed key (or why it does not parse), the 32-byte signed
/// digest, and the signature.
#[derive(Clone)]
pub(crate) struct Item {
    pub(crate) key: Result<Key, KeyError>,
    pub(crate) digest: [u8; 32],
    pub(crate) signature: [u8; 64],
}

/// A signature whose encodings parse, ready for the equation.
#[allow(non_snake_case)]
struct Term {
    index: usize,
    R: EdwardsPoint,
    s: Scalar,
    k: Scalar,
}

/// What a batch found.
pub(crate) struct Outcome {
    /// The answer for every item, equal to the single check's.
    pub(crate) results: Vec<Result<(), VerifyError>>,
    /// Chunks whose equation failed and were checked one by one.
    pub(crate) fallbacks: u64,
}

pub(crate) fn verify(items: &[Item]) -> Outcome {
    let mut results = Vec::with_capacity(items.len());
    let mut terms = Vec::with_capacity(items.len().min(CHUNK));
    for (index, item) in items.iter().enumerate() {
        match parse(index, item) {
            Ok(term) => {
                results.push(Ok(()));
                terms.push(term);
            }
            Err(error) => results.push(Err(error)),
        }
    }
    let mut fallbacks = 0;
    for chunk in terms.chunks(CHUNK) {
        if chunk.len() > 1 {
            if equation_holds(items, chunk) {
                continue;
            }
            fallbacks += 1;
        }
        for term in chunk {
            let item = &items[term.index];
            if let Ok(key) = &item.key {
                results[term.index] = verify_digest(key, &item.digest, &item.signature);
            }
        }
    }
    Outcome { results, fallbacks }
}

/// The encoding checks of ZIP-215: `s` canonical, `R` any encoding of a
/// curve point; and `k = SHA-512(R ‖ A ‖ M)` over the bytes as sent.
#[allow(non_snake_case)]
fn parse(index: usize, item: &Item) -> Result<Term, VerifyError> {
    let key = item.key.as_ref().map_err(|e| VerifyError::Key(*e))?;
    let mut r_bytes = [0u8; 32];
    r_bytes.copy_from_slice(&item.signature[..32]);
    let mut s_bytes = [0u8; 32];
    s_bytes.copy_from_slice(&item.signature[32..]);
    let s = Option::<Scalar>::from(Scalar::from_canonical_bytes(s_bytes))
        .ok_or(VerifyError::BadSignature)?;
    let R = CompressedEdwardsY(r_bytes)
        .decompress()
        .ok_or(VerifyError::BadSignature)?;
    let hash = Sha512::new()
        .chain_update(r_bytes)
        .chain_update(key.bytes)
        .chain_update(item.digest)
        .finalize();
    let mut wide = [0u8; 64];
    wide.copy_from_slice(&hash);
    Ok(Term {
        index,
        R,
        s,
        k: Scalar::from_bytes_mod_order_wide(&wide),
    })
}

/// Whether the chunk's combined equation holds.
fn equation_holds(items: &[Item], chunk: &[Term]) -> bool {
    holds(items, chunk, &coefficients(items, chunk))
}

/// The chunk's coefficients (D-140): 128-bit pieces of a BLAKE3 stream over
/// the count and every key, digest and signature of the chunk, in order, so
/// they are fixed only once every signature in it is.
fn coefficients(items: &[Item], chunk: &[Term]) -> Vec<Scalar> {
    let mut seed = blake3::Hasher::new_derive_key(COEFFICIENTS);
    seed.update(&(chunk.len() as u64).to_be_bytes());
    for term in chunk {
        let item = &items[term.index];
        if let Ok(key) = &item.key {
            seed.update(&key.bytes);
        }
        seed.update(&item.digest);
        seed.update(&item.signature);
    }
    let mut stream = seed.finalize_xof();
    chunk
        .iter()
        .map(|_| {
            let mut z = [0u8; 16];
            stream.fill(&mut z);
            Scalar::from(u128::from_le_bytes(z))
        })
        .collect()
}

/// Whether the chunk's equation holds with coefficients `z`, one per term.
fn holds(items: &[Item], chunk: &[Term], z: &[Scalar]) -> bool {
    // One coefficient per distinct key: a sender signing many transactions
    // adds one point, not one per signature.
    let mut key_slot: BTreeMap<[u8; 32], usize> = BTreeMap::new();
    let mut key_points: Vec<EdwardsPoint> = Vec::new();
    let mut key_coeffs: Vec<Scalar> = Vec::new();
    let mut r_points = Vec::with_capacity(chunk.len());
    let mut r_coeffs = Vec::with_capacity(chunk.len());
    let mut b_coeff = Scalar::ZERO;
    for (term, &z) in chunk.iter().zip(z) {
        let Ok(key) = &items[term.index].key else {
            return false;
        };
        b_coeff -= z * term.s;
        let slot = *key_slot.entry(key.bytes).or_insert_with(|| {
            key_points.push(key.point);
            key_coeffs.push(Scalar::ZERO);
            key_points.len() - 1
        });
        key_coeffs[slot] += z * term.k;
        r_points.push(term.R);
        r_coeffs.push(z);
    }
    EdwardsPoint::vartime_multiscalar_mul(
        once(&b_coeff).chain(&key_coeffs).chain(&r_coeffs),
        once(&ED25519_BASEPOINT_POINT)
            .chain(&key_points)
            .chain(&r_points),
    )
    .mul_by_cofactor()
    .is_identity()
}

#[cfg(test)]
mod tests {
    use sagittarius_types::Domain;

    use super::*;
    use crate::Ed25519Signer;
    use crate::ed25519::parse_key;
    use crate::hash::digest;

    fn item(seed: u8) -> Item {
        let signer = Ed25519Signer::from_seed([seed; 32]);
        let statement = [seed];
        Item {
            key: parse_key(&signer.public_key()),
            digest: *digest(Domain::TransactionSignature, &statement).as_bytes(),
            signature: *signer
                .sign(Domain::TransactionSignature, &statement)
                .as_bytes(),
        }
    }

    fn terms(items: &[Item]) -> Vec<Term> {
        items
            .iter()
            .enumerate()
            .map(|(i, item)| parse(i, item).ok().unwrap())
            .collect()
    }

    fn set_s(item: &mut Item, s: Scalar) {
        item.signature[32..].copy_from_slice(s.as_bytes());
    }

    /// D-140 (E5.6 audit, 2026-11-10): coefficients known before the
    /// signatures are chosen would let a signer cancel two errors. Shifting
    /// `s_2` by `z_5` and `s_5` by `-z_2` leaves the weighted sum unchanged
    /// under the old coefficients, so that equation still holds; but the
    /// coefficients cover the signatures, so they change, the chunk falls
    /// back, and both are refused.
    #[test]
    fn signatures_tuned_to_earlier_coefficients_do_not_pass() {
        let items: Vec<Item> = (1..=8).map(item).collect();
        let before = terms(&items);
        assert!(equation_holds(&items, &before));
        let z = coefficients(&items, &before);
        let mut tuned = items.clone();
        set_s(&mut tuned[2], before[2].s + z[5]);
        set_s(&mut tuned[5], before[5].s - z[2]);
        let after = terms(&tuned);
        assert!(
            holds(&tuned, &after, &z),
            "the attack works on fixed coefficients"
        );
        assert_ne!(coefficients(&tuned, &after), z);
        let outcome = verify(&tuned);
        let refused: Vec<usize> = (0..tuned.len())
            .filter(|&i| outcome.results[i].is_err())
            .collect();
        assert_eq!(refused, [2, 5]);
        assert_eq!(outcome.fallbacks, 1);
        // Any change to a key, digest, signature or the count changes them.
        let mut other = items.clone();
        other[0].digest[0] ^= 1;
        assert_ne!(
            coefficients(&other, &terms(&other)),
            coefficients(&items, &before)
        );
        assert_ne!(
            coefficients(&items[..7], &before[..7]),
            coefficients(&items, &before)[..7]
        );
    }
}
