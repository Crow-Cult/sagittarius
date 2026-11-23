//! In-memory implementations of the runtime contracts.

use std::collections::{BTreeMap, HashMap};
use std::fmt;

use sagittarius_types::{
    BlockId, BlockStore, CommitId, CommitProof, Digest, ExecutionResult, Executor,
    ExecutorSnapshot, Height, JournalSequence, SafetyJournal, ValidatedBlock, VerifiedQc,
};

/// Where an injected journal failure strikes relative to the durable write.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum JournalFault {
    #[default]
    None,
    /// The next append fails and the record is not durable.
    BeforeWrite,
    /// The next append fails but the record is durable: the crash came after
    /// the write and before the acknowledgment.
    AfterWrite,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JournalUnavailable;

impl fmt::Display for JournalUnavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "journal unavailable")
    }
}

impl std::error::Error for JournalUnavailable {}

/// A journal with injectable crash points. [`MemoryJournal::restart`] keeps only
/// the durable records, as a real restart would.
#[derive(Clone, Debug)]
pub struct MemoryJournal<R> {
    durable: Vec<(JournalSequence, R)>,
    next: JournalSequence,
    fault: JournalFault,
}

impl<R> Default for MemoryJournal<R> {
    fn default() -> Self {
        Self {
            durable: Vec::new(),
            next: JournalSequence::new(1),
            fault: JournalFault::None,
        }
    }
}

impl<R: Clone> MemoryJournal<R> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Arms a one-shot fault for the next append.
    pub fn inject(&mut self, fault: JournalFault) {
        self.fault = fault;
    }

    /// The journal as recovered after a crash: durable records only, faults cleared.
    #[must_use]
    pub fn restart(&self) -> Self {
        Self {
            durable: self.durable.clone(),
            next: self.next,
            fault: JournalFault::None,
        }
    }

    pub fn len(&self) -> usize {
        self.durable.len()
    }

    pub fn is_empty(&self) -> bool {
        self.durable.is_empty()
    }
}

impl<R: Clone> SafetyJournal for MemoryJournal<R> {
    type Record = R;
    type Error = JournalUnavailable;

    fn append(&mut self, record: R) -> Result<JournalSequence, JournalUnavailable> {
        let fault = std::mem::take(&mut self.fault);
        if fault == JournalFault::BeforeWrite {
            return Err(JournalUnavailable);
        }
        let sequence = self.next;
        self.durable.push((sequence, record));
        self.next = sequence.checked_next().ok_or(JournalUnavailable)?;
        match fault {
            JournalFault::AfterWrite => Err(JournalUnavailable),
            _ => Ok(sequence),
        }
    }

    fn recover(&self) -> Result<Vec<(JournalSequence, R)>, JournalUnavailable> {
        Ok(self.durable.clone())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreError {
    UnknownBlock(BlockId),
    MissingParent(BlockId),
    /// A finalized block must be a child of the finalized tip.
    NotExtendingFinalized {
        block: BlockId,
    },
    PruneAboveFinalized {
        retain_from: Height,
        tip: Height,
    },
    /// The commit proof does not prove the batch's last block.
    BadProof {
        tip: BlockId,
    },
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownBlock(id) => write!(f, "unknown block {id}"),
            Self::MissingParent(id) => write!(f, "parent of {id} is not stored"),
            Self::NotExtendingFinalized { block } => {
                write!(f, "block {block} does not extend the finalized chain")
            }
            Self::PruneAboveFinalized { retain_from, tip } => {
                write!(f, "cannot prune to {retain_from} above finalized tip {tip}")
            }
            Self::BadProof { tip } => write!(f, "commit proof does not prove {tip}"),
        }
    }
}

impl std::error::Error for StoreError {}

#[derive(Clone, Debug)]
pub struct MemoryBlockStore {
    genesis_id: BlockId,
    blocks: HashMap<BlockId, ValidatedBlock>,
    qcs: HashMap<BlockId, VerifiedQc>,
    finalized: BTreeMap<Height, BlockId>,
    /// Commit proofs by batch tip height (D-65).
    proofs: BTreeMap<Height, CommitProof>,
    commits: Vec<CommitId>,
}

impl MemoryBlockStore {
    pub fn new(genesis_id: BlockId) -> Self {
        Self {
            genesis_id,
            blocks: HashMap::new(),
            qcs: HashMap::new(),
            finalized: BTreeMap::new(),
            proofs: BTreeMap::new(),
            commits: Vec::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.blocks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    /// Commit IDs in the order their batches were finalized.
    pub fn commits(&self) -> &[CommitId] {
        &self.commits
    }

    fn tip(&self) -> (Height, BlockId) {
        self.finalized
            .last_key_value()
            .map_or((Height::ZERO, self.genesis_id), |(h, id)| (*h, *id))
    }
}

impl BlockStore for MemoryBlockStore {
    type Error = StoreError;

    fn get(&self, id: &BlockId) -> Result<Option<ValidatedBlock>, StoreError> {
        Ok(self.blocks.get(id).cloned())
    }

    fn insert_validated(&mut self, block: ValidatedBlock) -> Result<(), StoreError> {
        let parent = block.header().parent_id;
        if parent != self.genesis_id && !self.blocks.contains_key(&parent) {
            return Err(StoreError::MissingParent(block.id()));
        }
        self.blocks.entry(block.id()).or_insert(block);
        Ok(())
    }

    fn index_qc(&mut self, qc: VerifiedQc) -> Result<(), StoreError> {
        let id = qc.block_id();
        if !self.blocks.contains_key(&id) {
            return Err(StoreError::UnknownBlock(id));
        }
        match self.qcs.get(&id) {
            Some(existing) if existing.view() >= qc.view() => {}
            _ => {
                self.qcs.insert(id, qc);
            }
        }
        Ok(())
    }

    fn qc_for(&self, id: &BlockId) -> Result<Option<VerifiedQc>, StoreError> {
        Ok(self.qcs.get(id).cloned())
    }

    fn finalize(
        &mut self,
        commit: CommitId,
        blocks: &[BlockId],
        proof: CommitProof,
    ) -> Result<(), StoreError> {
        let (mut height, mut tip) = self.tip();
        let mut batch = Vec::with_capacity(blocks.len());
        for id in blocks {
            let block = self.blocks.get(id).ok_or(StoreError::UnknownBlock(*id))?;
            let next = height.checked_next();
            if block.header().parent_id != tip || Some(block.height()) != next {
                return Err(StoreError::NotExtendingFinalized { block: *id });
            }
            height = block.height();
            tip = *id;
            batch.push((height, tip));
        }
        if !blocks.is_empty() && !proof.proves(&tip) {
            return Err(StoreError::BadProof { tip });
        }
        self.finalized.extend(batch);
        if !blocks.is_empty() {
            self.proofs.insert(height, proof);
        }
        self.commits.push(commit);
        Ok(())
    }

    fn commit_proof(&self, height: Height) -> Result<Option<CommitProof>, StoreError> {
        Ok(self.proofs.get(&height).cloned())
    }

    fn finalized_tip(&self) -> Result<(Height, BlockId), StoreError> {
        Ok(self.tip())
    }

    fn finalized_at(&self, height: Height) -> Result<Option<BlockId>, StoreError> {
        if height == Height::ZERO {
            return Ok(Some(self.genesis_id));
        }
        Ok(self.finalized.get(&height).copied())
    }

    fn prune(&mut self, retain_from: Height) -> Result<usize, StoreError> {
        let (tip, _) = self.tip();
        if retain_from > tip {
            return Err(StoreError::PruneAboveFinalized { retain_from, tip });
        }
        let finalized = &self.finalized;
        let before = self.blocks.len();
        self.blocks.retain(|id, block| {
            let height = block.height();
            if height > tip {
                return true;
            }
            finalized.get(&height) == Some(id) && height >= retain_from
        });
        self.qcs.retain(|id, _| self.blocks.contains_key(id));
        self.finalized = self.finalized.split_off(&retain_from);
        self.proofs = self.proofs.split_off(&retain_from);
        Ok(before - self.blocks.len())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExecutionError {
    OutOfOrder {
        expected: Height,
        found: Height,
    },
    /// A different block was already applied at this height.
    Conflict {
        height: Height,
    },
    BadSnapshot,
}

impl fmt::Display for ExecutionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfOrder { expected, found } => {
                write!(f, "block at height {found}, expected {expected}")
            }
            Self::Conflict { height } => write!(f, "a different block is applied at {height}"),
            Self::BadSnapshot => write!(f, "bad snapshot"),
        }
    }
}

impl std::error::Error for ExecutionError {}

/// Toy executor: the state root is a hash chain over applied block IDs and
/// payload entries, and each receipt is the entry's length as a big-endian u32.
#[derive(Clone, Debug)]
pub struct MockExecutor {
    root: Digest,
    last: Option<ExecutionResult>,
}

const MOCK_CONTEXT: &str = "sagittarius testkit mock-executor";

impl MockExecutor {
    pub fn new() -> Self {
        Self {
            root: Digest::new([0; 32]),
            last: None,
        }
    }

    pub fn state_root(&self) -> Digest {
        self.root
    }
}

impl Default for MockExecutor {
    fn default() -> Self {
        Self::new()
    }
}

impl Executor for MockExecutor {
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
        let mut hasher = blake3::Hasher::new_derive_key(MOCK_CONTEXT);
        hasher.update(self.root.as_bytes());
        hasher.update(block.id().as_bytes());
        let mut receipts = Vec::new();
        for tx in block.payload().transactions() {
            hasher.update(tx);
            let len = u32::try_from(tx.len()).unwrap_or(u32::MAX);
            receipts.push(len.to_be_bytes().to_vec());
        }
        self.root = Digest::new(*hasher.finalize().as_bytes());
        let result = ExecutionResult {
            block_id: block.id(),
            height: block.height(),
            state_root: self.root,
            receipts,
        };
        self.last = Some(result.clone());
        Ok(result)
    }

    fn applied_height(&self) -> Height {
        self.last.as_ref().map_or(Height::ZERO, |r| r.height)
    }

    /// The state is the root itself.
    fn snapshot(&self) -> Option<ExecutorSnapshot> {
        self.last.as_ref().map(|last| ExecutorSnapshot {
            height: last.height,
            block_id: last.block_id,
            state_root: self.root,
            state: self.root.as_bytes().to_vec(),
        })
    }

    fn restore(&mut self, snapshot: &ExecutorSnapshot) -> Result<(), ExecutionError> {
        if snapshot.height == Height::ZERO || snapshot.state != snapshot.state_root.as_bytes() {
            return Err(ExecutionError::BadSnapshot);
        }
        self.root = snapshot.state_root;
        self.last = Some(ExecutionResult {
            block_id: snapshot.block_id,
            height: snapshot.height,
            state_root: snapshot.state_root,
            receipts: Vec::new(),
        });
        Ok(())
    }
}
