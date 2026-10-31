//! Contracts between consensus and the components the runtime supplies.
//!
//! Implementations perform I/O and live outside the core crates; in-memory
//! mocks are in `sagittarius-testkit`.

use crate::block::ValidatedBlock;
use crate::cert::VerifiedQc;
use crate::primitives::{BlockId, CommitId, Digest, Height, JournalSequence};

/// Outcome of applying one committed block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExecutionResult {
    pub block_id: BlockId,
    pub height: Height,
    /// Application state commitment after the block.
    pub state_root: Digest,
    /// One opaque receipt per payload entry, in payload order.
    pub receipts: Vec<Vec<u8>>,
}

/// Deterministic state machine over committed blocks.
///
/// Blocks arrive in height order, starting at `applied_height() + 1`.
/// Re-applying the block at `applied_height()` must return the same result, so
/// replay after a crash between storage and execution is harmless. Applying a
/// block never rolls back finalized state.
pub trait Executor {
    type Error;

    fn apply_committed(&mut self, block: &ValidatedBlock) -> Result<ExecutionResult, Self::Error>;

    /// Height of the last applied block; genesis is height 0.
    fn applied_height(&self) -> Height;
}

/// Ordered, durable log of safety records (votes, timeouts, locks).
///
/// `append` returns only once the record is durable. Sequence numbers are
/// strictly increasing. An acknowledged record is never lost or rewritten; a
/// failed append may or may not have become durable, so recovery must accept
/// either.
pub trait SafetyJournal {
    type Record;
    type Error;

    fn append(&mut self, record: Self::Record) -> Result<JournalSequence, Self::Error>;

    /// Every durable record, in sequence order.
    fn recover(&self) -> Result<Vec<(JournalSequence, Self::Record)>, Self::Error>;
}

/// Validated blocks, their certificates, and the finalized chain.
pub trait BlockStore {
    type Error;

    fn get(&self, id: &BlockId) -> Result<Option<ValidatedBlock>, Self::Error>;

    /// Idempotent. The block's parent must already be stored or be genesis.
    fn insert_validated(&mut self, block: ValidatedBlock) -> Result<(), Self::Error>;

    /// Records a QC for a stored block. Keeps the highest-view QC per block.
    fn index_qc(&mut self, qc: VerifiedQc) -> Result<(), Self::Error>;

    fn qc_for(&self, id: &BlockId) -> Result<Option<VerifiedQc>, Self::Error>;

    /// Atomically extends the finalized chain by `blocks`, in ascending height,
    /// the first being a child of the current finalized tip. All or none.
    fn finalize(&mut self, commit: CommitId, blocks: &[BlockId]) -> Result<(), Self::Error>;

    /// Height and ID of the last finalized block; genesis before any commit.
    fn finalized_tip(&self) -> Result<(Height, BlockId), Self::Error>;

    fn finalized_at(&self, height: Height) -> Result<Option<BlockId>, Self::Error>;

    /// Drops blocks that conflict with the finalized chain and finalized
    /// blocks below `retain_from`, which must not exceed the finalized tip.
    /// Returns the number of blocks removed.
    fn prune(&mut self, retain_from: Height) -> Result<usize, Self::Error>;
}
