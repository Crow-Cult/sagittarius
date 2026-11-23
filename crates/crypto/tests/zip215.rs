//! E5.6 (D-137 to D-141): ZIP-215 validity, small-order keys refused, and
//! batch checks that answer exactly as single checks do.

use curve25519_dalek::constants::{ED25519_BASEPOINT_POINT, EIGHT_TORSION};
use curve25519_dalek::edwards::CompressedEdwardsY;
use curve25519_dalek::scalar::Scalar;
use ed25519_dalek::SigningKey;
use sagittarius_crypto::batch::CHUNK;
use sagittarius_crypto::{
    CachedVerifier, Ed25519Signer, Ed25519Verifier, KeyError, digest, validate_public_key, verify,
};
use sagittarius_types::{
    Domain, PublicKeyBytes, SignatureBytes, SignatureCheck, SignatureError, Verifier,
};
use sha2::{Digest as _, Sha512};

const DOMAIN: Domain = Domain::TransactionSignature;

/// Every encoding of a small-order point: the eight canonical ones, then the
/// non-canonical ones (`y + p` for small `y`, and sign bits set on `x = 0`).
fn small_order_encodings() -> Vec<[u8; 32]> {
    let mut out: Vec<[u8; 32]> = EIGHT_TORSION
        .iter()
        .map(|p| p.compress().to_bytes())
        .collect();
    let mut y1_sign = [0u8; 32];
    y1_sign[0] = 1;
    y1_sign[31] = 0x80;
    out.push(y1_sign);
    let mut minus_one_sign = [0xff; 32];
    minus_one_sign[0] = 0xec;
    out.push(minus_one_sign);
    for i in 0..19u8 {
        for sign in [0u8, 0x80] {
            let mut bytes = [0xff; 32];
            bytes[0] = 0xed + i;
            bytes[31] = 0x7f | sign;
            if let Some(point) = CompressedEdwardsY(bytes).decompress()
                && point.is_small_order()
            {
                out.push(bytes);
            }
        }
    }
    out
}

fn k(r: &[u8; 32], a: &[u8; 32], message: &[u8; 32]) -> Scalar {
    let hash = Sha512::new()
        .chain_update(r)
        .chain_update(a)
        .chain_update(message)
        .finalize();
    let mut wide = [0u8; 64];
    wide.copy_from_slice(&hash);
    Scalar::from_bytes_mod_order_wide(&wide)
}

/// A signature by `seed`'s key with the chosen `R` encoding: `s = k·a`, so
/// `[s]B - [k]A = 0` and the cofactored equation leaves only `[8]R`, which
/// vanishes for small-order `R`.
fn with_r(seed: u8, r: [u8; 32], statement: &[u8]) -> (PublicKeyBytes, SignatureBytes) {
    let key = SigningKey::from_bytes(&[seed; 32]);
    let a = key.verifying_key().to_bytes();
    let message = *digest(DOMAIN, statement).as_bytes();
    let s = k(&r, &a, &message) * key.to_scalar();
    let mut sig = [0u8; 64];
    sig[..32].copy_from_slice(&r);
    sig[32..].copy_from_slice(s.as_bytes());
    (PublicKeyBytes::new(a), SignatureBytes::new(sig))
}

#[test]
fn small_order_and_non_canonical_r_are_valid_under_zip215() {
    let encodings = small_order_encodings();
    assert!(encodings.len() > 8, "non-canonical encodings included");
    for r in encodings {
        let (key, sig) = with_r(9, r, b"edge");
        assert_eq!(verify(&key, DOMAIN, b"edge", &sig), Ok(()), "{r:02x?}");
        // The old rule refused every one of them.
        let strict = ed25519_dalek::VerifyingKey::from_bytes(key.as_bytes())
            .unwrap()
            .verify_strict(
                digest(DOMAIN, b"edge").as_bytes(),
                &ed25519_dalek::Signature::from_bytes(sig.as_bytes()),
            );
        assert!(strict.is_err());
        assert!(verify(&key, DOMAIN, b"other", &sig).is_err());
    }
}

#[test]
fn small_order_keys_are_refused_although_zip215_would_accept_them() {
    for a in small_order_encodings() {
        let mut sig = [0u8; 64];
        sig[..32].copy_from_slice(&a);
        // s = 0 with small-order A and R: valid under ZIP-215 alone.
        let reference = ed25519_zebra::VerificationKey::try_from(a)
            .unwrap()
            .verify(&ed25519_zebra::Signature::from_bytes(&sig), b"any");
        assert!(reference.is_ok());
        let key = PublicKeyBytes::new(a);
        let sig = SignatureBytes::new(sig);
        assert_eq!(
            Ed25519Verifier.verify(&key, DOMAIN, b"any", &sig),
            Err(SignatureError::InvalidKey)
        );
    }
}

/// The signature with `s` encoded as `s + L`: the same scalar, non-canonically.
fn with_s_plus_l(sig: &SignatureBytes) -> SignatureBytes {
    let l = Scalar::ZERO - Scalar::ONE; // L - 1
    let mut bytes = *sig.as_bytes();
    let s = Scalar::from_canonical_bytes(bytes[32..].try_into().unwrap()).unwrap();
    let mut wide = [0u8; 33];
    // s + L as a little-endian integer: (s + (L - 1)) + 1 without reduction.
    let mut carry = 1u16;
    for (i, (a, b)) in s.as_bytes().iter().zip(l.as_bytes()).enumerate() {
        let sum = u16::from(*a) + u16::from(*b) + carry;
        wide[i] = sum.to_le_bytes()[0];
        carry = sum >> 8;
    }
    wide[32] = carry.to_le_bytes()[0];
    assert_eq!(wide[32], 0, "s + L fits in 256 bits");
    bytes[32..].copy_from_slice(&wide[..32]);
    SignatureBytes::new(bytes)
}

/// The signature with `s + delta` (canonical) in place of `s`.
fn with_s_shifted(sig: &SignatureBytes, delta: Scalar) -> SignatureBytes {
    let mut bytes = *sig.as_bytes();
    let s = Scalar::from_canonical_bytes(bytes[32..].try_into().unwrap()).unwrap();
    bytes[32..].copy_from_slice((s + delta).as_bytes());
    SignatureBytes::new(bytes)
}

#[test]
fn a_non_canonical_s_is_refused() {
    let signer = Ed25519Signer::from_seed([4; 32]);
    let sig = signer.sign(DOMAIN, b"m");
    assert_eq!(verify(&signer.public_key(), DOMAIN, b"m", &sig), Ok(()));
    assert!(verify(&signer.public_key(), DOMAIN, b"m", &with_s_plus_l(&sig)).is_err());
}

/// A mix of every kind of answer, longer than a chunk.
fn mixed_cases() -> Vec<(PublicKeyBytes, Vec<u8>, SignatureBytes)> {
    let small = small_order_encodings();
    let mut cases = Vec::new();
    for i in 0..(2 * CHUNK + 37) {
        let seed = u8::try_from(i % 7).unwrap() + 1;
        let signer = Ed25519Signer::from_seed([seed; 32]);
        let statement = format!("tx {i}").into_bytes();
        let good = signer.sign(DOMAIN, &statement);
        let case = match i % 11 {
            // A forged signature: someone else's key signed it.
            3 => (
                signer.public_key(),
                statement.clone(),
                Ed25519Signer::from_seed([99; 32]).sign(DOMAIN, &statement),
            ),
            // Valid only under ZIP-215.
            5 => {
                let (key, sig) = with_r(seed, small[i % small.len()], &statement);
                (key, statement.clone(), sig)
            }
            // A small-order key.
            7 => (
                PublicKeyBytes::new(small[i % small.len()]),
                statement.clone(),
                good,
            ),
            // R not on the curve.
            8 => {
                let mut bytes = *good.as_bytes();
                bytes[..32].copy_from_slice(&[2u8; 32]);
                (
                    signer.public_key(),
                    statement.clone(),
                    SignatureBytes::new(bytes),
                )
            }
            // Signed in another domain.
            9 => (
                signer.public_key(),
                statement.clone(),
                signer.sign(Domain::VoteSignature, &statement),
            ),
            _ => (signer.public_key(), statement.clone(), good),
        };
        cases.push(case);
    }
    cases
}

fn checks(cases: &[(PublicKeyBytes, Vec<u8>, SignatureBytes)]) -> Vec<SignatureCheck<'_>> {
    cases
        .iter()
        .map(|(key, statement, signature)| SignatureCheck {
            key,
            domain: DOMAIN,
            statement,
            signature,
        })
        .collect()
}

#[test]
fn batches_answer_exactly_as_single_checks() {
    let cases = mixed_cases();
    let single: Vec<_> = cases
        .iter()
        .map(|(k, m, s)| Ed25519Verifier.verify(k, DOMAIN, m, s))
        .collect();
    assert!(single.iter().any(Result::is_ok));
    assert!(single.contains(&Err(SignatureError::BadSignature)));
    assert!(single.contains(&Err(SignatureError::InvalidKey)));
    // The reference library agrees with every single answer.
    for ((key, statement, sig), answer) in cases.iter().zip(&single) {
        let reference = ed25519_zebra::VerificationKey::try_from(*key.as_bytes()).and_then(|vk| {
            vk.verify(
                &ed25519_zebra::Signature::from_bytes(sig.as_bytes()),
                digest(DOMAIN, statement).as_bytes(),
            )
        });
        if *answer != Err(SignatureError::InvalidKey) {
            assert_eq!(reference.is_ok(), answer.is_ok());
        }
    }

    let batch = checks(&cases);
    assert_eq!(Ed25519Verifier.verify_batch(&batch), single);
    // Every prefix and suffix length, through chunk boundaries.
    for n in [0, 1, 2, CHUNK - 1, CHUNK, CHUNK + 1] {
        assert_eq!(Ed25519Verifier.verify_batch(&batch[..n]), single[..n]);
        let tail = batch.len() - n;
        assert_eq!(Ed25519Verifier.verify_batch(&batch[tail..]), single[tail..]);
    }

    let cached = CachedVerifier::default();
    assert_eq!(cached.verify_batch(&batch), single);
    let first = cached.stats();
    assert_eq!(first.hits, 0);
    assert_eq!(first.misses, batch.len() as u64);
    assert_eq!(first.batched, batch.len() as u64);
    assert!(
        first.fallbacks > 0,
        "bad signatures sent chunks to single checks"
    );
    // Again: the successes come from memory, the failures are checked again.
    assert_eq!(cached.verify_batch(&batch), single);
    let valid = single.iter().filter(|r| r.is_ok()).count() as u64;
    assert_eq!(cached.stats().hits, valid);
    // A single check after a batch is a lookup.
    let (key, statement, sig) = &cases[0];
    assert_eq!(cached.verify(key, DOMAIN, statement, sig), single[0]);
}

#[test]
fn an_all_valid_batch_passes_its_equation_and_one_bad_signature_is_found() {
    let cases: Vec<_> = mixed_cases()
        .into_iter()
        .filter(|(k, m, s)| Ed25519Verifier.verify(k, DOMAIN, m, s).is_ok())
        .collect();
    assert!(cases.len() > CHUNK);
    let cached = CachedVerifier::default();
    assert!(
        cached
            .verify_batch(&checks(&cases))
            .iter()
            .all(Result::is_ok)
    );
    assert_eq!(
        cached.stats().fallbacks,
        0,
        "the equation held for every chunk"
    );
    // The base point is not a valid R for these messages: one bad apple.
    let mut bad = cases.clone();
    let mut bytes = *bad[40].2.as_bytes();
    bytes[..32].copy_from_slice(ED25519_BASEPOINT_POINT.compress().as_bytes());
    bad[40].2 = SignatureBytes::new(bytes);
    let answers = Ed25519Verifier.verify_batch(&checks(&bad));
    assert_eq!(answers.iter().filter(|r| r.is_err()).count(), 1);
    assert!(answers[40].is_err());
}

/// Valid cases only, a few chunks' worth.
fn valid_cases() -> Vec<(PublicKeyBytes, Vec<u8>, SignatureBytes)> {
    mixed_cases()
        .into_iter()
        .filter(|(k, m, s)| Ed25519Verifier.verify(k, DOMAIN, m, s).is_ok())
        .collect()
}

/// The indices refused by both batch verifiers, which must agree.
fn refused(cases: &[(PublicKeyBytes, Vec<u8>, SignatureBytes)]) -> Vec<usize> {
    let plain = Ed25519Verifier.verify_batch(&checks(cases));
    assert_eq!(
        CachedVerifier::default().verify_batch(&checks(cases)),
        plain
    );
    (0..cases.len()).filter(|&i| plain[i].is_err()).collect()
}

/// D-140 (E5.6 audit, 2026-11-10): two bad signatures whose errors cancel
/// when the coefficients are equal (`s + 1` and `s - 1`, so the plain sum of
/// the `s` values is unchanged) are both refused, in one chunk and across
/// two.
#[test]
fn errors_that_cancel_under_equal_coefficients_are_still_caught() {
    let mut cases = valid_cases();
    assert!(cases.len() > CHUNK + 10);
    cases[3].2 = with_s_shifted(&cases[3].2, Scalar::ONE);
    cases[7].2 = with_s_shifted(&cases[7].2, -Scalar::ONE);
    assert_eq!(refused(&cases), [3, 7]);
    let mut across = valid_cases();
    across[3].2 = with_s_shifted(&across[3].2, Scalar::ONE);
    across[CHUNK + 3].2 = with_s_shifted(&across[CHUNK + 3].2, -Scalar::ONE);
    assert_eq!(refused(&across), [3, CHUNK + 3]);
}

/// The batch's own encoding checks (E5.6 audit, 2026-11-10): in a chunk
/// whose other signatures are all valid, so no fallback hides the answer, a
/// non-canonical `s` is refused although `s + L` satisfies the equation.
#[test]
fn a_non_canonical_s_is_refused_in_an_otherwise_valid_batch() {
    let mut cases = valid_cases();
    cases[5].2 = with_s_plus_l(&cases[5].2);
    assert_eq!(refused(&cases), [5]);
    assert_eq!(
        Ed25519Verifier.verify_batch(&checks(&cases))[5],
        Err(SignatureError::BadSignature)
    );
}

/// Prints single and batch costs per signature; run with `--ignored --nocapture`
/// in release.
#[test]
#[ignore = "timing; run by hand"]
// A speed measurement times itself; the verifier never reads a clock (D-185).
#[allow(clippy::disallowed_types, clippy::disallowed_methods)]
fn batch_speed() {
    let signers: Vec<_> = (0..64u8)
        .map(|i| Ed25519Signer::from_seed([i; 32]))
        .collect();
    let cases: Vec<_> = (0..4_096usize)
        .map(|i| {
            let signer = &signers[i % signers.len()];
            let statement = format!("tx {i}").into_bytes();
            let sig = signer.sign(DOMAIN, &statement);
            (signer.public_key(), statement, sig)
        })
        .collect();
    let start = std::time::Instant::now();
    for (k, m, s) in &cases {
        Ed25519Verifier.verify(k, DOMAIN, m, s).unwrap();
    }
    let single = start.elapsed();
    let start = std::time::Instant::now();
    assert!(
        Ed25519Verifier
            .verify_batch(&checks(&cases))
            .iter()
            .all(Result::is_ok)
    );
    let batch = start.elapsed();
    let per = |d: std::time::Duration| {
        d.as_secs_f64() * 1e6 / f64::from(u32::try_from(cases.len()).unwrap())
    };
    println!(
        "single {:.1} µs/signature, batch {:.1} µs/signature ({:.2}x)",
        per(single),
        per(batch),
        single.as_secs_f64() / batch.as_secs_f64()
    );
}

/// The cases and verdicts of `vectors/zip215.txt`, computed by an
/// independent Python verifier (`tools/vectors/gen.py`).
const VECTORS: &str = include_str!("vectors/zip215.txt");

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}

#[test]
fn rust_matches_the_independent_python_verdicts() {
    let fields: std::collections::BTreeMap<&str, Vec<u8>> = VECTORS
        .lines()
        .filter(|l| !l.starts_with('#'))
        .map(|l| {
            let (name, value) = l.split_once(' ').unwrap();
            (name, unhex(value))
        })
        .collect();
    let mut cases = Vec::new();
    let mut verdicts = Vec::new();
    for n in 0.. {
        let Some(key) = fields.get(format!("zip215_{n:02}_key").as_str()) else {
            break;
        };
        let field = |f: &str| fields[format!("zip215_{n:02}_{f}").as_str()].clone();
        cases.push((
            PublicKeyBytes::new(key.as_slice().try_into().unwrap()),
            field("statement"),
            SignatureBytes::new(field("signature").as_slice().try_into().unwrap()),
        ));
        verdicts.push(match field("verdict")[0] {
            0 => Ok(()),
            1 => Err(SignatureError::InvalidKey),
            _ => Err(SignatureError::BadSignature),
        });
    }
    assert!(cases.len() > 50, "{} cases", cases.len());
    // Keys with a small-order component (E5.6 audit, 2026-11-10) are valid
    // under the cofactored equation: three such cases verify.
    let mixed = cases
        .iter()
        .zip(&verdicts)
        .filter(|((key, _, _), verdict)| {
            verdict.is_ok()
                && !CompressedEdwardsY(*key.as_bytes())
                    .decompress()
                    .is_some_and(|p| p.is_torsion_free())
        })
        .count();
    assert_eq!(mixed, 3);
    for (n, ((key, statement, sig), verdict)) in cases.iter().zip(&verdicts).enumerate() {
        assert_eq!(
            Ed25519Verifier.verify(key, DOMAIN, statement, sig),
            *verdict,
            "case {n}"
        );
    }
    assert_eq!(Ed25519Verifier.verify_batch(&checks(&cases)), verdicts);
    assert_eq!(
        CachedVerifier::default().verify_batch(&checks(&cases)),
        verdicts
    );
}

/// D-142: a non-canonical encoding of a point that is not of small order is a
/// valid key for signature checks (ZIP-215) but cannot register a validator,
/// so one point cannot hold two validator IDs.
#[test]
fn validators_need_canonical_keys_signature_checks_do_not() {
    let mut found = 0;
    for y in 0..19u8 {
        for sign in [0u8, 0x80] {
            let mut bytes = [0xff; 32];
            bytes[0] = 0xed + y;
            bytes[31] = 0x7f | sign;
            let Some(point) = CompressedEdwardsY(bytes).decompress() else {
                continue;
            };
            if point.is_small_order() {
                continue;
            }
            found += 1;
            let key = PublicKeyBytes::new(bytes);
            assert_eq!(validate_public_key(&key), Err(KeyError::NonCanonical));
            // The same point, canonically encoded, registers.
            let canonical = PublicKeyBytes::new(point.compress().to_bytes());
            assert_ne!(canonical, key);
            assert_eq!(validate_public_key(&canonical), Ok(()));
            // Signature checks accept the key itself: a forgery fails on the
            // signature, not on the key.
            let forged = Ed25519Signer::from_seed([1; 32]).sign(DOMAIN, b"m");
            assert_eq!(
                Ed25519Verifier.verify(&key, DOMAIN, b"m", &forged),
                Err(SignatureError::BadSignature)
            );
        }
    }
    assert!(found > 0, "some non-canonical encodings are of large order");
    // Real keys are canonical.
    assert_eq!(
        validate_public_key(&Ed25519Signer::from_seed([2; 32]).public_key()),
        Ok(())
    );
}
