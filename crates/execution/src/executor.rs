//! The commit cursor and per-entry transaction rules (E3.4).

use std::fmt;

use sagittarius_types::{
    AccountId, Digest, ExecutionResult, Executor, ExecutorSnapshot, Hasher, Height,
    ProtocolContext, ProtocolLimits, Transaction, TransactionError, ValidatedBlock,
    VerifiedTransaction, Verifier, account_id,
};

use crate::body::{Body, BodyLimits};
use crate::receipt::Receipt;
use crate::state::KvState;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExecutionError {
    /// Blocks must arrive at `applied + 1` (or re-apply `applied`).
    OutOfOrder { expected: Height, found: Height },
    /// A different block was already applied at this height: finalized
    /// history disagrees with what execution saw. Fatal.
    Conflict { height: Height },
    /// A snapshot that does not decode or whose root does not recompute.
    BadSnapshot(&'static str),
}

impl fmt::Display for ExecutionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfOrder { expected, found } => {
                write!(f, "block at height {found}, expected {expected}")
            }
            Self::Conflict { height } => {
                write!(f, "a different block is already applied at {height}")
            }
            Self::BadSnapshot(why) => write!(f, "executor snapshot refused: {why}"),
        }
    }
}

impl std::error::Error for ExecutionError {}

/// Toy key-value executor (D-52) over D-17 transactions.
///
/// Per payload entry, in order: an entry that is not a transaction or is too
/// large is `Malformed`; a bad signature is `BadSignature`; a nonce below the
/// sender's next nonce is `StaleNonce` and above it `GappedNonce`, both
/// without effect. Otherwise the nonce advances; the body's operations apply
/// (`Applied`), or, if the body does not decode, nothing else changes
/// (`Malformed`).
///
/// The cursor is the applied height. Re-applying the last block returns the
/// same result, so a crash between finality and execution is harmless;
/// a different block at that height is a fatal [`ExecutionError::Conflict`].
#[derive(Clone, Debug)]
pub struct KvExecutor<H, V> {
    hasher: H,
    verifier: V,
    context: ProtocolContext,
    limits: ProtocolLimits,
    body_limits: BodyLimits,
    state: KvState,
    last: Option<ExecutionResult>,
}

impl<H: Hasher, V: Verifier> KvExecutor<H, V> {
    pub fn new(
        hasher: H,
        verifier: V,
        context: ProtocolContext,
        limits: ProtocolLimits,
        body_limits: BodyLimits,
    ) -> Self {
        Self {
            hasher,
            verifier,
            context,
            limits,
            body_limits,
            state: KvState::default(),
            last: None,
        }
    }

    pub fn state(&self) -> &KvState {
        &self.state
    }

    pub fn account(&self, sender: &sagittarius_types::PublicKeyBytes) -> AccountId {
        account_id(&self.hasher, sender)
    }

    /// The sender's next expected nonce.
    pub fn nonce(&self, account: &AccountId) -> u64 {
        self.state.nonce(account)
    }

    /// The result of the last applied block, if any.
    pub fn last_result(&self) -> Option<&ExecutionResult> {
        self.last.as_ref()
    }

    /// The current state root (genesis state at height 0 has none yet).
    pub fn state_root(&self) -> Option<Digest> {
        self.last.as_ref().map(|r| r.state_root)
    }

    /// Executes one payload entry, decoded and signature-checked with the
    /// rest of its block (`None`: it does not decode).
    fn execute(
        &mut self,
        checked: Option<Result<VerifiedTransaction, TransactionError>>,
    ) -> Receipt {
        let verified = match checked {
            None | Some(Err(TransactionError::TooLarge { .. })) => return Receipt::Malformed,
            Some(Err(TransactionError::Signature(_))) => return Receipt::BadSignature,
            Some(Ok(v)) => v,
        };
        let account = verified.account();
        let tx = verified.transaction();
        let expected = self.state.nonce(&account);
        if tx.nonce < expected {
            return Receipt::StaleNonce {
                expected,
                got: tx.nonce,
            };
        }
        if tx.nonce > expected {
            return Receipt::GappedNonce {
                expected,
                got: tx.nonce,
            };
        }
        self.state.advance_nonce(&self.hasher, account);
        match Body::decode(&tx.body, &self.body_limits) {
            Ok(body) => {
                self.state.apply(&self.hasher, account, body.ops);
                Receipt::Applied
            }
            Err(_) => Receipt::Malformed,
        }
    }
}

impl<H: Hasher, V: Verifier> Executor for KvExecutor<H, V> {
    type Error = ExecutionError;

    fn apply_committed(
        &mut self,
        block: &ValidatedBlock,
    ) -> Result<ExecutionResult, ExecutionError> {
        let applied = self.applied_height();
        if let Some(last) = &self.last
            && block.height() == applied
        {
            return if last.block_id == block.id() {
                Ok(last.clone())
            } else {
                Err(ExecutionError::Conflict { height: applied })
            };
        }
        let expected = applied.checked_next().unwrap_or(applied);
        if block.height() != expected {
            return Err(ExecutionError::OutOfOrder {
                expected,
                found: block.height(),
            });
        }
        // One batch of signature checks for the whole block (D-137).
        let receipts = Transaction::verify_entries(
            block.payload().transactions(),
            &self.context,
            &self.limits,
            &self.hasher,
            &self.verifier,
        )
        .into_iter()
        .map(|checked| self.execute(checked).to_bytes())
        .collect();
        let result = ExecutionResult {
            block_id: block.id(),
            height: block.height(),
            state_root: self.state.root(&self.hasher, block.height(), &block.id()),
            receipts,
        };
        self.last = Some(result.clone());
        Ok(result)
    }

    fn applied_height(&self) -> Height {
        self.last.as_ref().map_or(Height::ZERO, |r| r.height)
    }

    fn snapshot(&self) -> Option<ExecutorSnapshot> {
        self.last.as_ref().map(|last| ExecutorSnapshot {
            height: last.height,
            block_id: last.block_id,
            state_root: last.state_root,
            state: self.state.to_bytes(),
        })
    }

    fn restore(&mut self, snapshot: &ExecutorSnapshot) -> Result<(), ExecutionError> {
        if snapshot.height == Height::ZERO {
            return Err(ExecutionError::BadSnapshot("height zero"));
        }
        let state = KvState::from_bytes(&self.hasher, &snapshot.state)
            .map_err(|_| ExecutionError::BadSnapshot("state does not decode"))?;
        if state.root(&self.hasher, snapshot.height, &snapshot.block_id) != snapshot.state_root {
            return Err(ExecutionError::BadSnapshot("root does not recompute"));
        }
        self.state = state;
        self.last = Some(ExecutionResult {
            block_id: snapshot.block_id,
            height: snapshot.height,
            state_root: snapshot.state_root,
            receipts: Vec::new(),
        });
        Ok(())
    }
}
