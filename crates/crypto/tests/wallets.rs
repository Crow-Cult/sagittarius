//! W4.3 (D-212, D-213): the wallet checks against the Ethereum and Solana
//! parts of `crates/orderbook/tests/vectors/wallets.txt`, written by the
//! independent reference in `tools/vectors/gen.py`, and against EIP-712's
//! published example.

use std::collections::BTreeMap;

use curve25519_dalek::constants::EIGHT_TORSION;
use sagittarius_crypto::WalletChecks;
use sagittarius_crypto::wallet::{keccak256, recover_ethereum, verify_message};
use sagittarius_types::{PublicKeyBytes, SignatureBytes, SignatureError, WalletVerifier};

const VECTORS: &str = include_str!("../../orderbook/tests/vectors/wallets.txt");
const OCMS_DOMAIN: &[u8] = b"\xffsolana offchain";

/// secp256k1's group order `n`.
const N: [u8; 32] = hex32("fffffffffffffffffffffffffffffffebaaedce6af48a03bbfd25e8cd0364141");

fn vectors() -> BTreeMap<&'static str, Vec<u8>> {
    VECTORS
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .map(|l| {
            let (name, hex) = l.split_once(' ').expect("name hex");
            (name, decode(hex))
        })
        .collect()
}

fn decode(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("hex"))
        .collect()
}

const fn hex32(s: &str) -> [u8; 32] {
    let b = s.as_bytes();
    let mut out = [0; 32];
    let mut i = 0;
    while i < 32 {
        out[i] = nibble(b[2 * i]) * 16 + nibble(b[2 * i + 1]);
        i += 1;
    }
    out
}

const fn nibble(c: u8) -> u8 {
    match c {
        b'0'..=b'9' => c - b'0',
        b'a'..=b'f' => c - b'a' + 10,
        _ => panic!("hex"),
    }
}

fn array<const L: usize>(bytes: &[u8]) -> [u8; L] {
    bytes.try_into().expect("length")
}

/// `n − s`, the malleable twin's `s`.
fn negate(s: &[u8]) -> [u8; 32] {
    let mut out = [0; 32];
    let mut borrow = 0i16;
    for i in (0..32).rev() {
        let mut d = i16::from(N[i]) - i16::from(s[i]) - borrow;
        borrow = i16::from(d < 0);
        if d < 0 {
            d += 256;
        }
        out[i] = u8::try_from(d).expect("byte");
    }
    out
}

/// An Ethereum wallet action entry: `0x02 ‖ 0x01 ‖ address [20] ‖ … ‖ r ‖ s ‖ v`.
fn eth_parts(entry: &[u8]) -> ([u8; 20], [u8; 65]) {
    assert_eq!(&entry[..2], &[0x02, 0x01]);
    (array(&entry[2..22]), array(&entry[entry.len() - 65..]))
}

/// A Solana wallet action entry: `0x02 ‖ 0x02 ‖ address [32] ‖ … ‖ format ‖ signature [64]`.
fn sol_parts(entry: &[u8]) -> (PublicKeyBytes, u8, SignatureBytes) {
    assert_eq!(&entry[..2], &[0x02, 0x02]);
    (
        PublicKeyBytes::new(array(&entry[2..34])),
        entry[entry.len() - 65],
        SignatureBytes::new(array(&entry[entry.len() - 64..])),
    )
}

#[test]
fn ethereum_approvals_and_revocations_recover_the_wallets_address() {
    let v = vectors();
    for (entry, digest) in [
        ("eth.approve.entry", "eth.approve.digest"),
        ("eth.revoke.entry", "eth.revoke.digest"),
    ] {
        let (address, signature) = eth_parts(&v[entry]);
        assert_eq!(address.as_slice(), v["eth.address"].as_slice(), "{entry}");
        let digest = array(&v[digest]);
        assert_eq!(
            recover_ethereum(&digest, &signature),
            Ok(address),
            "{entry}"
        );
        assert_eq!(
            WalletChecks.recover_ethereum(&digest, &signature),
            Ok(address)
        );
    }
}

#[test]
fn ethereum_forgeries_do_not_recover_the_named_address() {
    let v = vectors();
    let digest = array(&v["eth.approve.digest"]);
    let wallet: [u8; 20] = array(&v["eth.address"]);
    // The malleable twin: the same key, refused for its high s.
    let (_, twin) = eth_parts(&v["forged.eth.high_s"]);
    assert_eq!(
        recover_ethereum(&digest, &twin),
        Err(SignatureError::BadSignature)
    );
    // Signed for another chain: recovers some other key.
    let (_, other) = eth_parts(&v["forged.eth.other_chain"]);
    assert_ne!(recover_ethereum(&digest, &other), Ok(wallet));
    // The right signature, another address in the entry.
    let (named, signature) = eth_parts(&v["forged.eth.other_address"]);
    assert_ne!(named, wallet);
    assert_eq!(recover_ethereum(&digest, &signature), Ok(wallet));
}

#[test]
fn eip712s_published_example_recovers_its_signer_and_refuses_its_twins() {
    // EIP-712's Mail example: the digest, and the signature by
    // keccak256("cow"), whose address is 0xCD2a…D826.
    let digest = hex32("be609aee343fb3c4b28e1df9e632fca64fcfaede20f02e86244efddf30957bd2");
    let r = hex32("4355c47d63924e8a72e509b65029052eb6c299d53a04e167c5775fd466751c9d");
    let s = hex32("07299936d304c153f6443dfa05f40ff007d72911b6f72307f996231605b91562");
    let cow: [u8; 20] = array(&decode("cd2a3d9f938e13cd947ec05abc7fe734df8dd826"));
    let sign = |r: [u8; 32], s: [u8; 32], v: u8| -> [u8; 65] {
        let mut out = [0; 65];
        out[..32].copy_from_slice(&r);
        out[32..64].copy_from_slice(&s);
        out[64] = v;
        out
    };
    assert_eq!(recover_ethereum(&digest, &sign(r, s, 28)), Ok(cow));
    // The other parity recovers another key.
    assert_ne!(recover_ethereum(&digest, &sign(r, s, 27)), Ok(cow));
    let bad = Err(SignatureError::BadSignature);
    assert_eq!(recover_ethereum(&digest, &sign(r, negate(&s), 27)), bad);
    for v in [0, 1, 26, 29, 35, 255] {
        assert_eq!(recover_ethereum(&digest, &sign(r, s, v)), bad, "v = {v}");
    }
    assert_eq!(recover_ethereum(&digest, &sign([0; 32], s, 28)), bad);
    assert_eq!(recover_ethereum(&digest, &sign(r, [0; 32], 28)), bad);
    assert_eq!(recover_ethereum(&digest, &sign(N, s, 28)), bad);
    assert_eq!(recover_ethereum(&digest, &sign(r, N, 28)), bad);
}

#[test]
fn keccak_rebuilds_the_typed_data_domain_separator() {
    let v = vectors();
    let domain_type = &v["eip712.domain_type"];
    assert_eq!(
        domain_type.as_slice(),
        b"EIP712Domain(string name,string version)"
    );
    let mut encoded = keccak256(domain_type).to_vec();
    encoded.extend(keccak256(b"Sagittarius"));
    encoded.extend(keccak256(b"1"));
    assert_eq!(
        keccak256(&encoded).as_slice(),
        v["eip712.domain_separator"].as_slice()
    );
    assert_eq!(
        WalletChecks.keccak256(b"Sagittarius"),
        keccak256(b"Sagittarius")
    );
}

#[test]
fn solana_signatures_verify_over_the_envelope_or_the_raw_text_as_named() {
    let v = vectors();
    let text = &v["sol.approve.text"];
    let envelope = &v["sol.approve.envelope"];
    let address = &v["sol.address"];
    // The off-chain message v1: domain, version 1, one signer, the text.
    let mut built = OCMS_DOMAIN.to_vec();
    built.extend([1, 1]);
    built.extend(address);
    built.extend(text);
    assert_eq!(&built, envelope);

    let (key, format, signature) = sol_parts(&v["sol.approve.ocms.entry"]);
    assert_eq!(format, 0);
    assert_eq!(verify_message(&key, envelope, &signature), Ok(()));
    assert_eq!(
        verify_message(&key, text, &signature),
        Err(SignatureError::BadSignature)
    );
    let (key, format, signature) = sol_parts(&v["sol.approve.raw.entry"]);
    assert_eq!(format, 1);
    assert_eq!(WalletChecks.verify_message(&key, text, &signature), Ok(()));
    // The raw text's signature claimed as the envelope's.
    let (key, format, signature) = sol_parts(&v["forged.sol.raw_as_envelope"]);
    assert_eq!(format, 0);
    assert_eq!(
        verify_message(&key, envelope, &signature),
        Err(SignatureError::BadSignature)
    );

    // The revocation, its envelope built here from its text.
    let (key, _, signature) = sol_parts(&v["sol.revoke.ocms.entry"]);
    let mut revoke = OCMS_DOMAIN.to_vec();
    revoke.extend([1, 1]);
    revoke.extend(address);
    revoke.extend(&v["sol.revoke.text"]);
    assert_eq!(verify_message(&key, &revoke, &signature), Ok(()));
}

#[test]
fn small_order_wallet_keys_are_refused() {
    let signature = SignatureBytes::new([0; 64]);
    for point in EIGHT_TORSION {
        let key = PublicKeyBytes::new(point.compress().to_bytes());
        assert_eq!(
            verify_message(&key, b"any", &signature),
            Err(SignatureError::InvalidKey)
        );
    }
}
