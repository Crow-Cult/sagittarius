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
use crate::scheme::{Hasher, SignatureCheck, SignatureError, Signer, Verifier};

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

/// Payload entry kinds from protocol version 2 (D-149, D-157): an entry is
/// `kind ‖ body`. Before version 2 every entry is a transaction, untagged.
pub const ENTRY_TRANSACTION: u8 = 0x00;
/// A validator-set change (D-149), executed from E6.3.
pub const ENTRY_SET_CHANGE: u8 = 0x01;
/// A wallet approving or revoking an agent key (D-209, D-212), from protocol
/// version 4; executed by the exchange.
pub const ENTRY_WALLET_ACTION: u8 = 0x02;
/// An agent's transaction for a wallet account (D-209, D-212), from protocol
/// version 4; executed by the exchange.
pub const ENTRY_AGENT_TRANSACTION: u8 = 0x03;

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

    /// The transaction bytes in a payload entry: the whole entry before
    /// version 2; from it, the bytes after an [`ENTRY_TRANSACTION`] kind, and
    /// `None` for any other kind or an empty entry (D-157).
    pub fn entry_body<'a>(entry: &'a [u8], context: &ProtocolContext) -> Option<&'a [u8]> {
        if !context.is_v2() {
            return Some(entry);
        }
        match entry.split_first() {
            Some((&ENTRY_TRANSACTION, body)) => Some(body),
            _ => None,
        }
    }

    /// The payload entry carrying transaction bytes `tx`: `tx` itself before
    /// version 2, `ENTRY_TRANSACTION ‖ tx` from it.
    pub fn to_entry(tx: &[u8], context: &ProtocolContext) -> Vec<u8> {
        if !context.is_v2() {
            return tx.to_vec();
        }
        let mut entry = Vec::with_capacity(1 + tx.len());
        entry.push(ENTRY_TRANSACTION);
        entry.extend_from_slice(tx);
        entry
    }

    /// The limits a submitted transaction must meet so that its payload entry
    /// meets `limits`: from version 2 the kind byte takes one byte of
    /// `max_tx_bytes`.
    pub fn submission_limits(limits: &ProtocolLimits, context: &ProtocolContext) -> ProtocolLimits {
        let mut limits = *limits;
        if context.is_v2() {
            limits.max_tx_bytes = limits.max_tx_bytes.saturating_sub(1);
        }
        limits
    }

    /// Decodes transaction bytes, rejecting them above `max_tx_bytes`.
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

    /// [`Transaction::verify`] for many transactions, their signatures
    /// checked as one batch (D-137); each answer equals the single one.
    pub fn verify_all(
        txs: Vec<Self>,
        context: &ProtocolContext,
        limits: &ProtocolLimits,
        hasher: &impl Hasher,
        verifier: &impl Verifier,
    ) -> Vec<Result<VerifiedTransaction, TransactionError>> {
        let sized: Vec<Result<Self, TransactionError>> = txs
            .into_iter()
            .map(|tx| {
                let len = tx.to_canonical_bytes().len();
                if len > limits.max_tx_bytes as usize {
                    Err(TransactionError::TooLarge {
                        len,
                        max: limits.max_tx_bytes,
                    })
                } else {
                    Ok(tx)
                }
            })
            .collect();
        let preimages: Vec<Vec<u8>> = sized
            .iter()
            .flatten()
            .map(|tx| preimage(context, &tx.sender, tx.nonce, &tx.body))
            .collect();
        let checks: Vec<SignatureCheck<'_>> = sized
            .iter()
            .flatten()
            .zip(&preimages)
            .map(|(tx, preimage)| SignatureCheck {
                key: &tx.sender,
                domain: Domain::TransactionSignature,
                statement: preimage,
                signature: &tx.signature,
            })
            .collect();
        let mut signatures = verifier.verify_batch(&checks).into_iter();
        drop(checks);
        sized
            .into_iter()
            .map(|tx| {
                let tx = tx?;
                signatures
                    .next()
                    .unwrap_or(Err(SignatureError::BadSignature))
                    .map_err(TransactionError::Signature)?;
                Ok(VerifiedTransaction {
                    id: tx.id(hasher, context),
                    account: account_id(hasher, &tx.sender),
                    tx,
                })
            })
            .collect()
    }

    /// Decodes and verifies payload entries, as [`Transaction::decode_entry`]
    /// then [`Transaction::verify`] would, with one batch of signature
    /// checks. `None` marks an entry that does not decode.
    /// Entries that are not transactions (D-157) answer `None`, as entries
    /// that do not decode do.
    pub fn verify_entries(
        entries: &[Vec<u8>],
        context: &ProtocolContext,
        limits: &ProtocolLimits,
        hasher: &impl Hasher,
        verifier: &impl Verifier,
    ) -> Vec<Option<Result<VerifiedTransaction, TransactionError>>> {
        let decoded: Vec<Option<Self>> = entries
            .iter()
            .map(|entry| {
                Self::entry_body(entry, context).and_then(|tx| Self::decode_entry(tx, limits).ok())
            })
            .collect();
        let present: Vec<bool> = decoded.iter().map(Option::is_some).collect();
        let txs = decoded.into_iter().flatten().collect();
        let mut answers = Self::verify_all(txs, context, limits, hasher, verifier).into_iter();
        present
            .into_iter()
            .map(|decoded| if decoded { answers.next() } else { None })
            .collect()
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
    fn batched_entries_answer_as_decode_then_verify() {
        let ctx = context(1);
        let limits = ProtocolLimits {
            max_tx_bytes: 200,
            ..ProtocolLimits::DEFAULT
        };
        let good = Transaction::sign(&FakeScheme::signer(1), &ctx, 0, b"a".to_vec());
        let mut forged = Transaction::sign(&FakeScheme::signer(2), &ctx, 0, b"b".to_vec());
        forged.nonce = 1;
        let entries = vec![
            good.to_canonical_bytes(),
            vec![1, 2, 3],
            forged.to_canonical_bytes(),
            Transaction::sign(&FakeScheme::signer(3), &ctx, 4, vec![0; 300]).to_canonical_bytes(),
            Transaction::sign(&FakeScheme::signer(3), &ctx, 5, b"c".to_vec()).to_canonical_bytes(),
        ];
        let batched =
            Transaction::verify_entries(&entries, &ctx, &limits, &FakeHasher, &FakeScheme);
        let single: Vec<_> = entries
            .iter()
            .map(|e| {
                Transaction::decode_entry(e, &limits)
                    .ok()
                    .map(|tx| tx.verify(&ctx, &limits, &FakeHasher, &FakeScheme))
            })
            .collect();
        assert_eq!(batched, single);
        assert!(matches!(batched[0], Some(Ok(_))));
        assert_eq!(batched[1], None);
        assert!(matches!(
            batched[2],
            Some(Err(TransactionError::Signature(_)))
        ));
        assert_eq!(batched[3], None, "oversized entries do not decode");
        assert!(matches!(batched[4], Some(Ok(_))));
        // Without the entry limit, the size check answers as `verify` does.
        let big = Transaction::sign(&FakeScheme::signer(3), &ctx, 4, vec![0; 300]);
        assert_eq!(
            Transaction::verify_all(vec![big.clone()], &ctx, &limits, &FakeHasher, &FakeScheme),
            vec![big.verify(&ctx, &limits, &FakeHasher, &FakeScheme)]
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
