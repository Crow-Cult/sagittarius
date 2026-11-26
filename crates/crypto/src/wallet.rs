//! Checks of signatures made by wallets of other chains (W4, D-209, D-212,
//! D-213).
//!
//! - **Ethereum.** Keccak-256 (`sha3`'s Keccak, Ethereum's padding) and
//!   secp256k1 public-key recovery (`k256`). Only recovery runs on chain: a
//!   wallet signs, the chain recovers the key and compares its address. The
//!   signature must have a low `s`, so each one has a single encoding.
//! - **Solana.** Ed25519 over the exact bytes the wallet signed, under the
//!   ZIP-215 rules every other signature follows (D-137).

use k256::ecdsa::{RecoveryId, Signature, VerifyingKey};
use k256::elliptic_curve::scalar::IsHigh;
use sagittarius_types::{PublicKeyBytes, SignatureBytes, SignatureError, WalletVerifier};
use sha3::{Digest as _, Keccak256};

use crate::ed25519::{parse_key, verify_message_bytes};

/// Keccak-256 as Ethereum uses it.
pub fn keccak256(bytes: &[u8]) -> [u8; 32] {
    Keccak256::digest(bytes).into()
}

/// The Ethereum address of an uncompressed secp256k1 public key: the last 20
/// bytes of the Keccak-256 of its 64 coordinate bytes.
pub fn ethereum_address(key: &VerifyingKey) -> [u8; 20] {
    let point = key.to_sec1_point(false);
    let hash = keccak256(&point.as_bytes()[1..]);
    let mut address = [0; 20];
    address.copy_from_slice(&hash[12..]);
    address
}

/// The address that signed `digest`, from `r ‖ s ‖ v` (D-212): `v` is 27 or
/// 28, `r` and `s` in `[1, n − 1]`, `s ≤ n / 2`.
pub fn recover_ethereum(
    digest: &[u8; 32],
    signature: &[u8; 65],
) -> Result<[u8; 20], SignatureError> {
    let v = signature[64];
    let parity = match v {
        27 => false,
        28 => true,
        _ => return Err(SignatureError::BadSignature),
    };
    let sig = Signature::from_slice(&signature[..64]).map_err(|_| SignatureError::BadSignature)?;
    if bool::from(sig.s().is_high()) {
        return Err(SignatureError::BadSignature);
    }
    let id = RecoveryId::new(parity, false);
    let key = VerifyingKey::recover_from_prehash(digest, &sig, id)
        .map_err(|_| SignatureError::BadSignature)?;
    Ok(ethereum_address(&key))
}

/// Ed25519 over `message` itself (D-212): a Solana wallet's off-chain
/// message or raw text.
pub fn verify_message(
    key: &PublicKeyBytes,
    message: &[u8],
    signature: &SignatureBytes,
) -> Result<(), SignatureError> {
    let key = parse_key(key).map_err(|_| SignatureError::InvalidKey)?;
    verify_message_bytes(&key, message, signature.as_bytes())
        .map_err(|_| SignatureError::BadSignature)
}

/// [`WalletVerifier`] for nodes and tests.
#[derive(Clone, Copy, Debug, Default)]
pub struct WalletChecks;

impl WalletVerifier for WalletChecks {
    fn keccak256(&self, bytes: &[u8]) -> [u8; 32] {
        keccak256(bytes)
    }

    fn recover_ethereum(
        &self,
        digest: &[u8; 32],
        signature: &[u8; 65],
    ) -> Result<[u8; 20], SignatureError> {
        recover_ethereum(digest, signature)
    }

    fn verify_message(
        &self,
        key: &PublicKeyBytes,
        message: &[u8],
        signature: &SignatureBytes,
    ) -> Result<(), SignatureError> {
        verify_message(key, message, signature)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keccak_is_ethereums_not_sha3() {
        assert_eq!(
            keccak256(b""),
            hex32("c5d2460186f7233c927e7db2dcc703c0e500b653ca82273b7bfad8045d85a470")
        );
        // SHA3-256 of the empty string differs (padding 0x06, not 0x01).
        assert_ne!(
            keccak256(b""),
            hex32("a7ffc6f8bf1ed76651c14756a061d662f580ff4de43b49fa82d80a4b80f8434a")
        );
    }

    fn hex32(s: &str) -> [u8; 32] {
        let mut out = [0; 32];
        for (i, byte) in out.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap();
        }
        out
    }
}
