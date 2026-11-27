//! The commit cursor and per-entry transaction rules (E3.4).

use std::fmt;

use sagittarius_types::{
    AccountId, Digest, ExecutionResult, Executor, ExecutorSnapshot, Hasher, Height,
    ProtocolContext, ProtocolLimits, Transaction, TransactionError, ValidatedBlock,
    VerifiedTransaction, Verifier, account_id,
};

use crate::body::{Body, BodyLimits};
use crate::receipt::Receipt;
use crate::state::{KvState, SNAPSHOT_VERSION_SYSTEM};
use crate::system::{SystemState, set_change_body};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExecutionError {
    /// Blocks must arrive at `applied + 1` (or re-apply `applied`).
    OutOfOrder { expected: Height, found: Height },
    /// A different block was already applied at this height: finalized
    /// history disagrees with what execution saw. Fatal.
    Conflict { height: Height },
    /// A snapshot that does not decode or whose root does not recompute.
    BadSnapshot(&'static str),
    /// Version 5 (D-219): at the boundary of `epoch` every member was caught
    /// or under-bonded, so no set can take over. The chain halts there.
    NoValidators { epoch: u64 },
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
            Self::NoValidators { epoch } => write!(
                f,
                "no validator is left for the epoch after {epoch}: every member was caught or under-bonded"
            ),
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
    /// The validator sets, on version 2 chains (D-161).
    system: Option<SystemState>,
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
            system: None,
            last: None,
        }
    }

    /// Keeps the validator sets in state (version 2, D-161), starting from
    /// `system` at genesis.
    #[must_use]
    pub fn with_system(mut self, system: SystemState) -> Self {
        self.system = Some(system);
        self
    }

    pub fn system(&self) -> Option<&SystemState> {
        self.system.as_ref()
    }

    /// At a boundary height just executed, the next epoch's set hash
    /// (D-152, D-159).
    pub fn boundary_set_hash(&self, height: Height) -> Option<Digest> {
        self.system
            .as_ref()
            .and_then(|s| s.boundary_set_hash(&self.hasher, height))
    }

    fn root(&self, height: Height, block_id: &sagittarius_types::BlockId) -> Digest {
        self.state.root_with(
            &self.hasher,
            height,
            block_id,
            self.system.as_ref().map(SystemState::accumulator),
        )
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

    /// The state and system section of `snapshot`, in the format this
    /// chain's version uses (D-164).
    fn decode_snapshot(
        &self,
        snapshot: &ExecutorSnapshot,
    ) -> Result<(KvState, Option<SystemState>), ExecutionError> {
        let bad = |_| ExecutionError::BadSnapshot("state does not decode");
        let Some(system) = &self.system else {
            return KvState::from_bytes(&self.hasher, &snapshot.state)
                .map(|s| (s, None))
                .map_err(bad);
        };
        let (&version, rest) = snapshot
            .state
            .split_first()
            .ok_or(ExecutionError::BadSnapshot("empty snapshot"))?;
        if version != SNAPSHOT_VERSION_SYSTEM {
            return Err(ExecutionError::BadSnapshot(
                "snapshot format of another version",
            ));
        }
        let mut reader = sagittarius_types::Reader::new(
            rest,
            sagittarius_types::DecodeLimits::new(u32::MAX, u32::MAX),
        );
        let state = KvState::decode_contents(&self.hasher, &mut reader).map_err(bad)?;
        let restored =
            SystemState::decode_section(&self.hasher, system.epoch_length(), &mut reader)
                .map_err(bad)?;
        reader.finish().map_err(bad)?;
        if restored.epoch() != restored.epoch_of(snapshot.height) {
            return Err(ExecutionError::BadSnapshot(
                "system epoch is not the height's",
            ));
        }
        Ok((state, Some(restored)))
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
        if let Some(system) = &mut self.system {
            system.enter(&self.hasher, block.height());
        }
        let entries = block.payload().transactions();
        // One batch of signature checks for the whole block (D-137).
        let checked = Transaction::verify_entries(
            entries,
            &self.context,
            &self.limits,
            &self.hasher,
            &self.verifier,
        );
        let mut receipts = Vec::with_capacity(entries.len());
        for (entry, checked) in entries.iter().zip(checked) {
            let receipt = match (set_change_body(entry, &self.context), &mut self.system) {
                (Some(body), Some(system)) => system
                    .apply_set_change(body, &self.context, &self.hasher, &self.verifier)
                    .map_or(Receipt::Malformed, Receipt::SetChange),
                _ => self.execute(checked),
            };
            receipts.push(receipt.to_bytes());
        }
        let result = ExecutionResult {
            block_id: block.id(),
            height: block.height(),
            state_root: self.root(block.height(), &block.id()),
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
            state: match &self.system {
                None => self.state.to_bytes(),
                // D-164: the contents, then the system section.
                Some(system) => {
                    let mut out = vec![SNAPSHOT_VERSION_SYSTEM];
                    self.state.encode_contents(&mut out);
                    system.encode_section(&mut out);
                    out
                }
            },
        })
    }

    fn restore(&mut self, snapshot: &ExecutorSnapshot) -> Result<(), ExecutionError> {
        if snapshot.height == Height::ZERO {
            return Err(ExecutionError::BadSnapshot("height zero"));
        }
        let (state, system) = self.decode_snapshot(snapshot)?;
        let root = state.root_with(
            &self.hasher,
            snapshot.height,
            &snapshot.block_id,
            system.as_ref().map(SystemState::accumulator),
        );
        if root != snapshot.state_root {
            return Err(ExecutionError::BadSnapshot("root does not recompute"));
        }
        self.state = state;
        self.system = system;
        self.last = Some(ExecutionResult {
            block_id: snapshot.block_id,
            height: snapshot.height,
            state_root: snapshot.state_root,
            receipts: Vec::new(),
        });
        Ok(())
    }
}
