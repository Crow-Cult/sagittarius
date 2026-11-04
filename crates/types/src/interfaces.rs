//! Contracts between consensus and the components the runtime supplies.
//!
//! Implementations perform I/O and live outside the core crates; in-memory
//! mocks are in `sagittarius-testkit`.

use crate::block::ValidatedBlock;
use crate::cert::{VerifiedParent, VerifiedQc};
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

/// Why a finalized batch is final (commit rule C1): `tip_qc` certifies the
/// batch's last block in view `v`; `child` extends it in round `v + 1` with
/// `tip_qc` as its justify, and `child_qc` certifies `child`. Served with
/// committed ranges so a lagging node can verify them (D-60, D-65).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitProof {
    pub tip_qc: VerifiedQc,
    pub child: ValidatedBlock,
    pub child_qc: VerifiedQc,
}

impl CommitProof {
    /// Whether this proof finalizes `tip`: the certificates are already
    /// verified (they are `VerifiedQc`s), so only their links are checked.
    pub fn proves(&self, tip: &BlockId) -> bool {
        let child = &self.child;
        let justified = matches!(
            child.justify(),
            VerifiedParent::Quorum(qc) if qc.block_id() == *tip && qc.view() == self.tip_qc.view()
        );
        self.tip_qc.block_id() == *tip
            && child.header().parent_id == *tip
            && justified
            && self.tip_qc.view().checked_next() == Some(child.round())
            && self.child_qc.block_id() == child.id()
            && self.child_qc.view() == child.round()
    }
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
    /// the first being a child of the current finalized tip, and keeps
    /// `proof`, which must prove the last block. All or none.
    fn finalize(
        &mut self,
        commit: CommitId,
        blocks: &[BlockId],
        proof: CommitProof,
    ) -> Result<(), Self::Error>;

    /// The proof kept for the batch whose last block is at `height`, if a
    /// batch ended there (and it was not pruned).
    fn commit_proof(&self, height: Height) -> Result<Option<CommitProof>, Self::Error>;

    /// Height and ID of the last finalized block; genesis before any commit.
    fn finalized_tip(&self) -> Result<(Height, BlockId), Self::Error>;

    fn finalized_at(&self, height: Height) -> Result<Option<BlockId>, Self::Error>;

    /// Finalized blocks `from..=to`, ascending, or `None` unless every one is
    /// finalized and retained (D-83). The default reads them one by one; a
    /// durable store reads them in one anchored pass (D-80).
    fn finalized_range(
        &self,
        from: Height,
        to: Height,
    ) -> Result<Option<Vec<ValidatedBlock>>, Self::Error> {
        let mut out = Vec::new();
        let mut height = from;
        while height <= to {
            let Some(id) = self.finalized_at(height)? else {
                return Ok(None);
            };
            let Some(block) = self.get(&id)? else {
                return Ok(None);
            };
            if height == Height::ZERO || block.height() != height {
                return Ok(None);
            }
            out.push(block);
            let Some(next) = height.checked_next() else {
                break;
            };
            height = next;
        }
        Ok(Some(out))
    }

    /// Drops blocks that conflict with the finalized chain, and finalized
    /// blocks and commit proofs below `retain_from`, which must not exceed the
    /// finalized tip. Returns the number of blocks removed.
    fn prune(&mut self, retain_from: Height) -> Result<usize, Self::Error>;
}
