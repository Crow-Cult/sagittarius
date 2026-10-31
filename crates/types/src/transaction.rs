//! Toy transaction envelope for the MVP executor (decision D-17).
//!
//! Consensus never decodes transactions; payload entries are opaque bytes. The
//! executor reads each entry with [`Transaction::decode_entry`].

use std::fmt;

use crate::codec::{Decode, DecodeError, DecodeLimits, Encode, Reader, decode_exact, encode_bytes};
use crate::context::ProtocolContext;
use crate::domain::Domain;
use crate::params::ProtocolLimits;
use crate::primitives::{AccountId, PublicKeyBytes, SignatureBytes, TxId};
use crate::scheme::{Hasher, SignatureError, Signer, Verifier};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transaction {
    pub sender: PublicKeyBytes,
    /// Strictly sequential per sender; execution rejects stale or gapped nonces.
    pub nonce: u64,
    pub body: Vec<u8>,
    pub signature: SignatureBytes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransactionError {
    TooLarge { len: usize, max: u32 },
    Signature(SignatureError),
}

impl fmt::Display for TransactionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge { len, max } => write!(f, "transaction of {len} bytes exceeds {max}"),
            Self::Signature(e) => write!(f, "transaction signature: {e}"),
        }
    }
}

impl std::error::Error for TransactionError {}

/// `context ‖ sender ‖ nonce ‖ body`: the preimage of both the transaction ID
/// and the signed digest.
fn preimage(
    context: &ProtocolContext,
    sender: &PublicKeyBytes,
    nonce: u64,
    body: &[u8],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(34 + 32 + 8 + 4 + body.len());
    context.encode(&mut out);
    sender.encode(&mut out);
    nonce.encode(&mut out);
    encode_bytes(body, &mut out);
    out
}

pub fn account_id(hasher: &impl Hasher, sender: &PublicKeyBytes) -> AccountId {
    AccountId::new(hasher.digest(Domain::AccountId, sender.as_bytes()))
}

impl Transaction {
    pub fn sign(
        signer: &impl Signer,
        context: &ProtocolContext,
        nonce: u64,
        body: Vec<u8>,
    ) -> Self {
        let sender = signer.public_key();
        let signature = signer.sign(
            Domain::TransactionSignature,
            &preimage(context, &sender, nonce, &body),
        );
        Self {
            sender,
            nonce,
            body,
            signature,
        }
    }

    pub fn id(&self, hasher: &impl Hasher, context: &ProtocolContext) -> TxId {
        TxId::new(hasher.digest(
            Domain::Transaction,
            &preimage(context, &self.sender, self.nonce, &self.body),
        ))
    }

    /// Decodes one payload entry, rejecting entries above `max_tx_bytes`.
    pub fn decode_entry(bytes: &[u8], limits: &ProtocolLimits) -> Result<Self, DecodeError> {
        if bytes.len() > limits.max_tx_bytes as usize {
            return Err(DecodeError::Invalid("transaction exceeds max_tx_bytes"));
        }
        decode_exact(bytes, DecodeLimits::new(limits.max_tx_bytes, 0))
    }

    pub fn verify(
        self,
        context: &ProtocolContext,
        limits: &ProtocolLimits,
        hasher: &impl Hasher,
        verifier: &impl Verifier,
    ) -> Result<VerifiedTransaction, TransactionError> {
        let len = self.to_canonical_bytes().len();
        if len > limits.max_tx_bytes as usize {
            return Err(TransactionError::TooLarge {
                len,
                max: limits.max_tx_bytes,
            });
        }
        verifier
            .verify(
                &self.sender,
                Domain::TransactionSignature,
                &preimage(context, &self.sender, self.nonce, &self.body),
                &self.signature,
            )
            .map_err(TransactionError::Signature)?;
        Ok(VerifiedTransaction {
            id: self.id(hasher, context),
            account: account_id(hasher, &self.sender),
            tx: self,
        })
    }
}

impl Encode for Transaction {
    fn encode(&self, out: &mut Vec<u8>) {
        self.sender.encode(out);
        self.nonce.encode(out);
        encode_bytes(&self.body, out);
        self.signature.encode(out);
    }
}

impl Decode for Transaction {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            sender: PublicKeyBytes::decode(reader)?,
            nonce: u64::decode(reader)?,
            body: reader.bytes()?.to_vec(),
            signature: SignatureBytes::decode(reader)?,
        })
    }
}

/// A transaction whose size and signature have been checked. Nonce and balance
/// checks belong to execution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedTransaction {
    tx: Transaction,
    id: TxId,
    account: AccountId,
}

impl VerifiedTransaction {
    pub fn transaction(&self) -> &Transaction {
        &self.tx
    }

    pub fn id(&self) -> TxId {
        self.id
    }

    pub fn account(&self) -> AccountId {
        self.account
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_scheme::{FakeHasher, FakeScheme, context};

    #[test]
    fn signed_transaction_verifies_and_binds_every_field() {
        let signer = FakeScheme::signer(1);
        let ctx = context(1);
        let limits = ProtocolLimits::DEFAULT;
        let tx = Transaction::sign(&signer, &ctx, 7, b"body".to_vec());
        let verified = tx
            .clone()
            .verify(&ctx, &limits, &FakeHasher, &FakeScheme)
            .unwrap();
        assert_eq!(
            verified.account(),
            account_id(&FakeHasher, &signer.public_key())
        );

        let mut other_nonce = tx.clone();
        other_nonce.nonce = 8;
        let mut other_body = tx.clone();
        other_body.body.push(0);
        for forged in [other_nonce, other_body] {
            assert_eq!(
                forged.verify(&ctx, &limits, &FakeHasher, &FakeScheme),
                Err(TransactionError::Signature(SignatureError::BadSignature))
            );
        }
        assert_eq!(
            tx.verify(&context(2), &limits, &FakeHasher, &FakeScheme),
            Err(TransactionError::Signature(SignatureError::BadSignature))
        );
    }

    #[test]
    fn entry_decoding_round_trips_and_bounds_size() {
        let tx = Transaction::sign(&FakeScheme::signer(1), &context(1), 0, vec![9; 10]);
        let bytes = tx.to_canonical_bytes();
        let fits = ProtocolLimits {
            max_tx_bytes: u32::try_from(bytes.len()).unwrap(),
            ..ProtocolLimits::DEFAULT
        };
        assert_eq!(Transaction::decode_entry(&bytes, &fits), Ok(tx.clone()));
        let tight = ProtocolLimits {
            max_tx_bytes: fits.max_tx_bytes - 1,
            ..fits
        };
        assert!(Transaction::decode_entry(&bytes, &tight).is_err());
        assert_eq!(
            tx.verify(&context(1), &tight, &FakeHasher, &FakeScheme),
            Err(TransactionError::TooLarge {
                len: bytes.len(),
                max: tight.max_tx_bytes
            })
        );
    }
}
