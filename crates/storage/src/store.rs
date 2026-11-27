//! The block store (D-78, D-80) on `redb`.
//!
//! Tables hold canonical bytes only:
//!
//! | Table | Key | Value |
//! | --- | --- | --- |
//! | `blocks` | block ID | `Block` |
//! | `pending` | block ID | height, for stored blocks not yet final |
//! | `qcs` | block ID | highest-view `QuorumCertificate` |
//! | `finalized` | height | block ID |
//! | `proofs` | batch tip height | `tip_qc ‖ child Block ‖ child_qc` (D-65) |
//! | `meta` | `"tip"` | `height u64 ‖ block ID` |
//! | `snapshots` | height | executor snapshot bytes (D-100), newest two |
//! | `state_certs` | height | `StateCertificate` (D-127), the newest [`STATE_CERTS_KEPT`] and those at snapshot heights |
//! | `tree_certs` | height | `StateCertificate` under commitment 2 (protocol version 3, D-203), kept like `state_certs` |
//!
//! A finality batch is one durable transaction; inserting a block, indexing
//! a QC, and pruning are not forced to disk (losing them costs liveness only,
//! and a later durable commit persists them). Nothing read back is trusted:
//! a finalized block becomes a [`ValidatedBlock`] again only by anchored
//! validation up to the commit proof of its batch, whose two QCs are verified
//! (D-80); a stored QC is verified on read; blocks not yet final are
//! revalidated in full when the store opens and kept in memory.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::path::Path;

use redb::{
    Database, Durability, ReadableDatabase, ReadableTable, StorageBackend, TableDefinition,
    WriteTransaction,
};
use sagittarius_types::{
    Block, BlockId, BlockStore, BlockValidator, CommitId, CommitProof, Decode, DecodeLimits,
    DecodeWith, Digest, Encode, EpochNumber, EpochRecord, HashedIds, Hasher, Height, ParentRef,
    QuorumCertificate, Reader, ValidatedBlock, ValidatorEntry, ValidatorSet, VerifiedQc, Verifier,
    Wire, decode_exact, decode_exact_with,
};

use crate::crashpoint;

const META: TableDefinition<&str, &[u8]> = TableDefinition::new("meta");
const BLOCKS: TableDefinition<&[u8; 32], &[u8]> = TableDefinition::new("blocks");
const PENDING: TableDefinition<&[u8; 32], u64> = TableDefinition::new("pending");
const QCS: TableDefinition<&[u8; 32], &[u8]> = TableDefinition::new("qcs");
const FINALIZED: TableDefinition<u64, &[u8; 32]> = TableDefinition::new("finalized");
const PROOFS: TableDefinition<u64, &[u8]> = TableDefinition::new("proofs");
const SNAPSHOTS: TableDefinition<u64, &[u8]> = TableDefinition::new("snapshots");
const STATE_CERTS: TableDefinition<u64, &[u8]> = TableDefinition::new("state_certs");
/// D-203: commitment 2 certificates, beside commitment 1's.
const TREE_CERTS: TableDefinition<u64, &[u8]> = TableDefinition::new("tree_certs");
/// Epoch records (E6.1, D-160) by epoch number, from the first handoff on
/// (D-165): each epoch's set and, once ended, its closing block.
const EPOCHS: TableDefinition<u64, &[u8]> = TableDefinition::new("epochs");
/// D-152, D-171: per epoch, the state certificate at its boundary, which
/// with the next epoch's record proves the next set. Never pruned.
const EPOCH_PROOFS: TableDefinition<u64, &[u8]> = TableDefinition::new("epoch_proofs");
/// Evidence held, as `(offender, ENTRY_EVIDENCE ‖ Evidence)`.
pub type HeldEvidence = Vec<([u8; 32], Vec<u8>)>;

/// M9 (D-218, D-221): evidence this node holds, by offender ID, persisted
/// before it is gossiped or proposed.
const EVIDENCE: TableDefinition<&[u8; 32], &[u8]> = TableDefinition::new("evidence");
/// M9 (D-221): the state claims this node signed, by `epoch ‖ height ‖
/// commitment`, so it never signs a second for one slot.
const STATE_CLAIMS: TableDefinition<&[u8; 17], &[u8]> = TableDefinition::new("state_claims");
/// Executor snapshots kept: the newest, and one to fall back on.
pub const SNAPSHOTS_KEPT: usize = 2;
/// State certificates kept besides those at snapshot heights (D-127).
pub const STATE_CERTS_KEPT: usize = 1_000;
const TIP: &str = "tip";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DbError {
    /// The database engine failed; the store refuses further writes.
    Db(String),
    /// Stored bytes failed decoding, validation, or anchoring.
    Corrupt(String),
    /// An earlier write failed; restart required.
    Failed,
    UnknownBlock(BlockId),
    MissingParent(BlockId),
    NotExtendingFinalized {
        block: BlockId,
    },
    PruneAboveFinalized {
        retain_from: Height,
        tip: Height,
    },
    BadProof {
        tip: BlockId,
    },
    /// A range outside the finalized and retained chain.
    NotRetained {
        from: Height,
        to: Height,
    },
    /// An epoch may begin only on the finalized tip at the current epoch's
    /// boundary, with the next epoch number (D-165).
    NotABoundary {
        tip: Height,
    },
    /// Stored data names an epoch this store has no record of.
    UnknownEpoch(EpochNumber),
    /// A second, different proof for an epoch this store already holds
    /// (D-171): another closing block or another next set.
    ConflictingEpoch(EpochNumber),
}

impl fmt::Display for DbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Db(e) => write!(f, "block store: {e}"),
            Self::Corrupt(e) => write!(f, "block store corrupt: {e}"),
            Self::Failed => write!(f, "block store failed earlier; restart required"),
            Self::UnknownBlock(id) => write!(f, "unknown block {id}"),
            Self::MissingParent(id) => write!(f, "parent of {id} is not stored"),
            Self::NotExtendingFinalized { block } => {
                write!(f, "block {block} does not extend the finalized chain")
            }
            Self::PruneAboveFinalized { retain_from, tip } => {
                write!(f, "cannot prune to {retain_from} above finalized tip {tip}")
            }
            Self::BadProof { tip } => write!(f, "commit proof does not prove {tip}"),
            Self::ConflictingEpoch(e) => {
                write!(
                    f,
                    "a different proof for epoch {e}, which this store already holds"
                )
            }
            Self::NotABoundary { tip } => {
                write!(f, "no epoch can begin on the finalized tip at {tip}")
            }
            Self::UnknownEpoch(e) => write!(f, "no record of epoch {e}"),
            Self::NotRetained { from, to } => {
                write!(f, "heights {from}..={to} are not finalized and retained")
            }
        }
    }
}

impl std::error::Error for DbError {}

fn engine(e: impl Into<redb::Error>) -> DbError {
    DbError::Db(e.into().to_string())
}

fn corrupt(what: impl fmt::Display) -> DbError {
    DbError::Corrupt(what.to_string())
}

fn key(id: &BlockId) -> &[u8; 32] {
    id.as_bytes()
}

fn block_id(bytes: &[u8; 32]) -> BlockId {
    BlockId::new(Digest::new(*bytes))
}

/// `tip_qc ‖ child ‖ child_qc`, then at an epoch's boundary `‖ u32 count ‖
/// bridge blocks` (D-168); a proof without a bridge keeps the earlier bytes.
fn encode_proof(proof: &CommitProof) -> Vec<u8> {
    let mut out = proof.tip_qc.qc().to_canonical_bytes();
    proof.child.to_block().encode(&mut out);
    proof.child_qc.qc().encode(&mut out);
    if !proof.bridge.is_empty() {
        let blocks: Vec<Block> = proof.bridge.iter().map(ValidatedBlock::to_block).collect();
        blocks.encode(&mut out);
    }
    out
}

/// D-171: one proven epoch for [`BlockDb::install_base`]: the epoch that
/// closed, its closing block, the next epoch's set, and the boundary
/// certificate's bytes.
pub type EpochLinkRecord = (EpochNumber, BlockId, Vec<ValidatorEntry>, Vec<u8>);

/// A held epoch proof: the boundary certificate's bytes and the next set.
pub type StoredLink = (Vec<u8>, Vec<ValidatorEntry>);

/// What recording proven epochs writes, and the validators after it.
struct EpochPlan<H, V> {
    validators: BTreeMap<EpochNumber, BlockValidator<H, V>>,
    current: EpochNumber,
    records: Vec<(u64, Vec<u8>)>,
    proofs: Vec<(u64, Vec<u8>)>,
}

/// A set's entries, as records and genesis encode them.
fn entries_of(set: &ValidatorSet) -> Vec<ValidatorEntry> {
    set.validators()
        .iter()
        .map(|v| ValidatorEntry {
            id: v.id(),
            public_key: *v.public_key(),
            voting_power: v.voting_power(),
        })
        .collect()
}

/// Blocks finalized, pending, and their certificates, in a `redb` database.
pub struct BlockDb<H, V> {
    db: Database,
    /// The current epoch's validator.
    validator: BlockValidator<H, V>,
    /// Every epoch's validator, the current one included, for reading back
    /// its blocks and proofs (D-165).
    epochs: BTreeMap<EpochNumber, BlockValidator<H, V>>,
    tip: ParentRef,
    /// Stored blocks above the finalized chain, validated in full.
    pending: HashMap<BlockId, ValidatedBlock>,
    failed: bool,
}

impl<H, V> fmt::Debug for BlockDb<H, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BlockDb")
            .field("tip", &self.tip)
            .field("pending", &self.pending.len())
            .field("failed", &self.failed)
            .finish_non_exhaustive()
    }
}

impl<H: Hasher, V: Verifier> BlockDb<H, V> {
    /// Opens (or creates) the store in the file at `path`.
    ///
    /// # Errors
    ///
    /// As [`Self::open_with_backend`].
    pub fn open(path: &Path, validator: BlockValidator<H, V>) -> Result<Self, DbError> {
        Self::load(Database::create(path).map_err(engine)?, validator)
    }

    /// Opens (or creates) the store on `backend`, as the faulty disks of
    /// the crash tests do.
    ///
    /// # Errors
    ///
    /// If the engine fails, the finalized tip's commit proof does not
    /// verify, or stored bytes are malformed.
    pub fn open_with_backend(
        backend: impl StorageBackend,
        validator: BlockValidator<H, V>,
    ) -> Result<Self, DbError> {
        let database = Database::builder()
            .create_with_backend(backend)
            .map_err(engine)?;
        Self::load(database, validator)
    }

    fn load(database: Database, validator: BlockValidator<H, V>) -> Result<Self, DbError> {
        let txn = database.begin_write().map_err(engine)?;
        {
            txn.open_table(META).map_err(engine)?;
            txn.open_table(BLOCKS).map_err(engine)?;
            txn.open_table(PENDING).map_err(engine)?;
            txn.open_table(QCS).map_err(engine)?;
            txn.open_table(FINALIZED).map_err(engine)?;
            txn.open_table(PROOFS).map_err(engine)?;
            txn.open_table(SNAPSHOTS).map_err(engine)?;
            txn.open_table(STATE_CERTS).map_err(engine)?;
            txn.open_table(TREE_CERTS).map_err(engine)?;
            txn.open_table(EPOCHS).map_err(engine)?;
            txn.open_table(EPOCH_PROOFS).map_err(engine)?;
            txn.open_table(EVIDENCE).map_err(engine)?;
            txn.open_table(STATE_CLAIMS).map_err(engine)?;
        }
        txn.commit().map_err(engine)?;
        let genesis = ParentRef::genesis(validator.certs().genesis_id());
        let epochs = Self::load_epochs(&database, &validator)?;
        let validator = epochs.values().next_back().cloned().unwrap_or(validator);
        let mut store = Self {
            db: database,
            validator,
            epochs,
            tip: genesis,
            pending: HashMap::new(),
            failed: false,
        };
        store.tip = store.load_tip()?;
        store.root_tip();
        store.load_pending()?;
        Ok(store)
    }

    fn wire(&self) -> Wire {
        self.validator.wire()
    }

    /// Every epoch's validator from the stored records; epoch 0 is
    /// `genesis`'s.
    fn load_epochs(
        database: &Database,
        genesis: &BlockValidator<H, V>,
    ) -> Result<BTreeMap<EpochNumber, BlockValidator<H, V>>, DbError> {
        let read = database.begin_read().map_err(engine)?;
        let table = read.open_table(EPOCHS).map_err(engine)?;
        let mut epochs = BTreeMap::from([(EpochNumber::ZERO, genesis.clone())]);
        let mut root = None;
        for entry in table.iter().map_err(engine)? {
            let (number, bytes) = entry.map_err(engine)?;
            let record: EpochRecord = decode_exact(bytes.value(), DecodeLimits::new(0, 0))
                .map_err(|e| corrupt(format_args!("epoch record {}: {e}", number.value())))?;
            if record.epoch.get() != number.value() {
                return Err(corrupt("epoch record under another number"));
            }
            if record.epoch != EpochNumber::ZERO {
                let root = root.ok_or_else(|| corrupt("an epoch without its predecessor's end"))?;
                let set = ValidatorSet::try_new(
                    record.epoch,
                    record.validators.clone(),
                    &HashedIds(genesis.hasher()),
                )
                .map_err(|e| corrupt(format_args!("epoch {} set: {e}", record.epoch)))?;
                epochs.insert(record.epoch, genesis.for_epoch(&set, root));
            }
            root = record.closing;
        }
        Ok(epochs)
    }

    /// The validator of `epoch`.
    fn validator_for(&self, epoch: EpochNumber) -> Result<&BlockValidator<H, V>, DbError> {
        self.epochs.get(&epoch).ok_or(DbError::UnknownEpoch(epoch))
    }

    /// The validator of `epoch`, if this store has its record (epoch 0
    /// always): for verifying that epoch's certificates (D-151 B3).
    pub fn validator_of(&self, epoch: EpochNumber) -> Option<&BlockValidator<H, V>> {
        self.epochs.get(&epoch)
    }

    /// The current epoch: the one the finalized chain is in, or begins next.
    pub fn epoch(&self) -> EpochNumber {
        self.validator.certs().set().epoch()
    }

    /// The validator of the current epoch, rooted at its first block's
    /// parent (D-166).
    pub fn validator(&self) -> &BlockValidator<H, V> {
        &self.validator
    }

    /// D-165: the finalized tip closes the current epoch; record that and
    /// begin the next one with `validators`, durably. Once begun, the tip is
    /// the new epoch's root rather than its boundary, so a second call is
    /// refused.
    ///
    /// # Errors
    ///
    /// [`DbError::NotABoundary`] unless the tip is the current epoch's
    /// boundary block; an invalid set; or an engine error.
    pub fn begin_epoch(&mut self, validators: Vec<ValidatorEntry>) -> Result<(), DbError> {
        let current = self.epoch();
        let length = self.wire().epoch_length.unwrap_or(0);
        if self.validator.boundary() != Some(self.tip.height) {
            return Err(DbError::NotABoundary {
                tip: self.tip.height,
            });
        }
        let next = EpochNumber::new(current.get() + 1);
        let set = ValidatorSet::try_new(
            next,
            validators.clone(),
            &HashedIds(self.validator.hasher()),
        )
        .map_err(|e| corrupt(format_args!("next set: {e}")))?;
        let entries = entries_of;
        let closed = EpochRecord {
            closing: Some(self.tip.id),
            ..EpochRecord::open(current, length, entries(self.validator.certs().set()))
        };
        let opened = EpochRecord::open(next, length, validators);
        let (closed_bytes, opened_bytes) =
            (closed.to_canonical_bytes(), opened.to_canonical_bytes());
        crashpoint::hit("store.begin_epoch.before_commit");
        self.write(Durability::Immediate, |txn| {
            let mut table = txn.open_table(EPOCHS).map_err(engine)?;
            table
                .insert(current.get(), closed_bytes.as_slice())
                .map_err(engine)?;
            table
                .insert(next.get(), opened_bytes.as_slice())
                .map_err(engine)?;
            Ok(())
        })?;
        crashpoint::hit("store.begin_epoch.after_commit");
        let validator = self.validator.for_epoch(&set, self.tip.id);
        self.epochs.insert(next, validator.clone());
        self.validator = validator;
        self.root_tip();
        Ok(())
    }

    /// The tip as the current epoch's root ranks for its children: view 0,
    /// like genesis (D-166).
    fn root_tip(&mut self) {
        if self.epoch() != EpochNumber::ZERO && self.tip.id == self.validator.certs().root() {
            self.tip.round = sagittarius_types::Round::ZERO;
        }
    }

    /// The finalized tip, checked against its commit proof.
    fn load_tip(&self) -> Result<ParentRef, DbError> {
        let read = self.db.begin_read().map_err(engine)?;
        let meta = read.open_table(META).map_err(engine)?;
        let Some(tip) = meta.get(TIP).map_err(engine)? else {
            return Ok(ParentRef::genesis(self.validator.certs().genesis_id()));
        };
        let bytes = tip.value();
        if bytes.len() != 40 {
            return Err(corrupt("tip record"));
        }
        let height = Height::new(u64::from_be_bytes(
            bytes[..8].try_into().map_err(|_| corrupt("tip record"))?,
        ));
        let id = block_id(bytes[8..].try_into().map_err(|_| corrupt("tip record"))?);
        let proof = self
            .read_proof(height)?
            .ok_or_else(|| corrupt(format_args!("no commit proof for tip {height}")))?;
        let tip = self
            .anchored(height, height, &proof)?
            .pop()
            .ok_or_else(|| corrupt("tip block"))?;
        if tip.id() != id || !proof.proves(&id) {
            return Err(corrupt(format_args!(
                "tip {height} does not match its proof"
            )));
        }
        Ok(tip.as_parent())
    }

    /// Revalidates every pending block in full, in height order, dropping
    /// those that no longer connect.
    fn load_pending(&mut self) -> Result<(), DbError> {
        let mut by_height: BTreeMap<u64, Vec<BlockId>> = BTreeMap::new();
        {
            let read = self.db.begin_read().map_err(engine)?;
            let pending = read.open_table(PENDING).map_err(engine)?;
            for entry in pending.iter().map_err(engine)? {
                let (id, height) = entry.map_err(engine)?;
                by_height
                    .entry(height.value())
                    .or_default()
                    .push(block_id(id.value()));
            }
        }
        let mut stale = Vec::new();
        for id in by_height.into_values().flatten() {
            let block = self
                .read_block(&id)?
                .ok_or_else(|| corrupt("pending block"))?;
            let parent_id = block.header.parent_id;
            let parent = if parent_id == self.tip.id {
                Some(self.tip)
            } else {
                self.pending.get(&parent_id).map(ValidatedBlock::as_parent)
            };
            match parent.map(|p| self.validator.validate_block(block, &p)) {
                Some(Ok(b)) if b.id() == id && b.height() > self.tip.height => {
                    self.pending.insert(id, b);
                }
                _ => stale.push(id),
            }
        }
        if !stale.is_empty() {
            self.write(Durability::None, |txn| {
                let mut blocks = txn.open_table(BLOCKS).map_err(engine)?;
                let mut pending = txn.open_table(PENDING).map_err(engine)?;
                let mut qcs = txn.open_table(QCS).map_err(engine)?;
                for id in &stale {
                    blocks.remove(key(id)).map_err(engine)?;
                    pending.remove(key(id)).map_err(engine)?;
                    qcs.remove(key(id)).map_err(engine)?;
                }
                Ok(())
            })?;
        }
        Ok(())
    }

    fn read_block(&self, id: &BlockId) -> Result<Option<Block>, DbError> {
        let read = self.db.begin_read().map_err(engine)?;
        let blocks = read.open_table(BLOCKS).map_err(engine)?;
        let Some(bytes) = blocks.get(key(id)).map_err(engine)? else {
            return Ok(None);
        };
        decode_exact_with::<Block>(bytes.value(), &self.wire())
            .map(Some)
            .map_err(|e| corrupt(format_args!("block {id}: {e}")))
    }

    fn decode_qc(&self, bytes: &[u8]) -> Result<VerifiedQc, DbError> {
        let qc: QuorumCertificate =
            decode_exact(bytes, DecodeLimits::new(0, 0)).map_err(corrupt)?;
        self.validator.certs().verify_qc(&qc).map_err(corrupt)
    }

    /// The stored proof for the batch ending at `height`, verified: both
    /// QCs by signature, the child anchored by its QC, and the links (C1).
    fn read_proof(&self, height: Height) -> Result<Option<CommitProof>, DbError> {
        let read = self.db.begin_read().map_err(engine)?;
        let proofs = read.open_table(PROOFS).map_err(engine)?;
        let Some(bytes) = proofs.get(height.get()).map_err(engine)? else {
            return Ok(None);
        };
        let bytes = bytes.value();
        let mut reader = Reader::new(bytes, DecodeLimits::new(0, 0));
        let tip_qc = QuorumCertificate::decode(&mut reader).map_err(corrupt)?;
        let at = bytes.len() - reader.remaining();
        let mut reader = Reader::new(&bytes[at..], self.wire().decode_limits());
        let child = Block::decode_with(&mut reader, &self.wire()).map_err(corrupt)?;
        let child_qc = QuorumCertificate::decode(&mut reader).map_err(corrupt)?;
        let mut bridge = Vec::new();
        if reader.remaining() > 0 {
            let count = u32::decode(&mut reader).map_err(corrupt)?;
            if count == 0 || count > self.wire().limits.max_sync_blocks {
                return Err(corrupt("proof bridge length"));
            }
            for _ in 0..count {
                bridge.push(Block::decode_with(&mut reader, &self.wire()).map_err(corrupt)?);
            }
        }
        reader.finish().map_err(corrupt)?;
        let validator = self.validator_for(tip_qc.epoch)?;
        let certs = validator.certs();
        let tip_qc = certs.verify_qc(&tip_qc).map_err(corrupt)?;
        let child_qc = certs.verify_qc(&child_qc).map_err(corrupt)?;
        let child = validator
            .validate_anchored(vec![child], &child_qc)
            .map_err(corrupt)?
            .pop()
            .ok_or_else(|| corrupt("proof child"))?;
        let bridge = if bridge.is_empty() {
            Vec::new()
        } else {
            validator
                .validate_anchored(bridge, &tip_qc)
                .map_err(corrupt)?
        };
        let tip = bridge
            .first()
            .map_or(tip_qc.block_id(), |b| b.header().parent_id);
        let proof = CommitProof {
            tip_qc,
            child,
            child_qc,
            bridge,
        };
        if !proof.proves(&tip) {
            return Err(corrupt(format_args!("proof at {height} does not link")));
        }
        Ok(Some(proof))
    }

    /// Finalized blocks `from..=to`, anchored by `proof`, whose certificate
    /// certifies the block at `to` or the last block of its bridge.
    fn anchored(
        &self,
        from: Height,
        to: Height,
        proof: &CommitProof,
    ) -> Result<Vec<ValidatedBlock>, DbError> {
        let read = self.db.begin_read().map_err(engine)?;
        let finalized = read.open_table(FINALIZED).map_err(engine)?;
        let blocks_table = read.open_table(BLOCKS).map_err(engine)?;
        let mut blocks = Vec::new();
        for entry in finalized.range(from.get()..=to.get()).map_err(engine)? {
            let (height, id) = entry.map_err(engine)?;
            let id = block_id(id.value());
            let bytes = blocks_table.get(key(&id)).map_err(engine)?.ok_or_else(|| {
                corrupt(format_args!("finalized block {} missing", height.value()))
            })?;
            let block = decode_exact_with::<Block>(bytes.value(), &self.wire())
                .map_err(|e| corrupt(format_args!("block {id}: {e}")))?;
            if block.header.height.get() != height.value() {
                return Err(corrupt(format_args!("block {id} at the wrong height")));
            }
            blocks.push(block);
        }
        if blocks.len() as u64 != to.get() - from.get() + 1 {
            return Err(corrupt(format_args!(
                "finalized range {from}..={to} has gaps"
            )));
        }
        let ids: Vec<BlockId> = finalized
            .range(from.get()..=to.get())
            .map_err(engine)?
            .map(|e| e.map(|(_, id)| block_id(id.value())).map_err(engine))
            .collect::<Result<_, _>>()?;
        // D-168: at an epoch's boundary the anchor certifies the last
        // suffix block of the proof's bridge, which links to `to`.
        let len = blocks.len();
        blocks.extend(proof.bridge.iter().map(ValidatedBlock::to_block));
        let mut out = self
            .validator_for(proof.tip_qc.epoch())?
            .validate_anchored(blocks, &proof.tip_qc)
            .map_err(corrupt)?;
        out.truncate(len);
        if out.iter().map(ValidatedBlock::id).ne(ids) {
            return Err(corrupt("finalized index does not match the blocks"));
        }
        Ok(out)
    }

    /// The lowest batch tip at or above `height`.
    fn batch_tip(&self, height: Height) -> Result<Option<Height>, DbError> {
        let read = self.db.begin_read().map_err(engine)?;
        let proofs = read.open_table(PROOFS).map_err(engine)?;
        let mut range = proofs.range(height.get()..).map_err(engine)?;
        range
            .next()
            .map(|e| e.map(|(h, _)| Height::new(h.value())).map_err(engine))
            .transpose()
    }

    /// Finalized blocks from `from` up to the end of the batch holding `to`,
    /// with that batch's commit proof: what a committed-range answer serves
    /// (D-66). Verifies two QCs whatever the length (D-80). A range never
    /// crosses an epoch's boundary: `to` is lowered to the boundary of
    /// `from`'s epoch, the end of a batch (D-151 B1).
    ///
    /// # Errors
    ///
    /// If `from..=to` is not finalized and retained, or stored bytes fail.
    pub fn range(
        &self,
        from: Height,
        to: Height,
    ) -> Result<(Vec<ValidatedBlock>, CommitProof), DbError> {
        if from == Height::ZERO
            || from > to
            || to > self.tip.height
            || self.finalized_at(from)?.is_none()
        {
            return Err(DbError::NotRetained { from, to });
        }
        let wire = self.wire();
        let to = match wire.epoch_length.filter(|_| wire.is_v2()) {
            Some(length) => to.min(Height::new(
                (from.get().saturating_sub(1) / length + 1).saturating_mul(length),
            )),
            None => to,
        };
        let tip = self
            .batch_tip(to)?
            .ok_or_else(|| corrupt(format_args!("no commit proof at or above {to}")))?;
        let proof = self
            .read_proof(tip)?
            .ok_or_else(|| corrupt("commit proof vanished"))?;
        let blocks = self.anchored(from, tip, &proof)?;
        Ok((blocks, proof))
    }

    /// Runs `f` in one write transaction committed with `durability`. Any
    /// engine error stops the store (D-79's rule, applied to storage).
    fn write(
        &mut self,
        durability: Durability,
        f: impl FnOnce(&WriteTransaction) -> Result<(), DbError>,
    ) -> Result<(), DbError> {
        if self.failed {
            return Err(DbError::Failed);
        }
        let result = (|| {
            let mut txn = self.db.begin_write().map_err(engine)?;
            txn.set_durability(durability).map_err(engine)?;
            f(&txn)?;
            txn.commit().map_err(engine)
        })();
        if let Err(DbError::Db(_)) = &result {
            self.failed = true;
        }
        result
    }

    /// Stores an executor snapshot taken after the finalized block at
    /// `height` (D-100), in one durable transaction, and drops all but the
    /// newest [`SNAPSHOTS_KEPT`]. The bytes are opaque here: whoever loads
    /// them checks them against the finalized chain.
    ///
    /// # Errors
    ///
    /// If `height` is above the finalized tip, or the engine fails.
    pub fn put_snapshot(&mut self, height: Height, bytes: &[u8]) -> Result<(), DbError> {
        if height == Height::ZERO || height > self.tip.height {
            return Err(DbError::NotRetained {
                from: height,
                to: height,
            });
        }
        self.write(Durability::Immediate, |txn| {
            let mut table = txn.open_table(SNAPSHOTS).map_err(engine)?;
            table.insert(height.get(), bytes).map_err(engine)?;
            let heights: Vec<u64> = table
                .iter()
                .map_err(engine)?
                .map(|e| e.map(|(h, _)| h.value()).map_err(engine))
                .collect::<Result<_, _>>()?;
            for old in heights.iter().rev().skip(SNAPSHOTS_KEPT) {
                table.remove(*old).map_err(engine)?;
            }
            Ok(())
        })?;
        Ok(())
    }

    /// Stored executor snapshots, newest first.
    ///
    /// # Errors
    ///
    /// If the engine fails.
    pub fn snapshots(&self) -> Result<Vec<(Height, Vec<u8>)>, DbError> {
        let read = self.db.begin_read().map_err(engine)?;
        let table = read.open_table(SNAPSHOTS).map_err(engine)?;
        let mut out = table
            .iter()
            .map_err(engine)?
            .map(|e| {
                e.map(|(h, b)| (Height::new(h.value()), b.value().to_vec()))
                    .map_err(engine)
            })
            .collect::<Result<Vec<_>, _>>()?;
        out.reverse();
        Ok(out)
    }

    /// Stores a state certificate's bytes (D-127) in one durable
    /// transaction, keeping the newest [`STATE_CERTS_KEPT`] and every one at
    /// a snapshot height. The bytes are opaque here; readers verify them.
    ///
    /// # Errors
    ///
    /// If the engine fails.
    pub fn put_state_cert(&mut self, height: Height, bytes: &[u8]) -> Result<(), DbError> {
        // D-171: a boundary's certificate is also its epoch's proof.
        let wire = self.wire();
        let closes = wire
            .epoch_length
            .filter(|l| {
                wire.is_v2() && *l > 0 && height.get() > 0 && height.get().is_multiple_of(*l)
            })
            .map(|l| height.get() / l - 1);
        self.put_cert(STATE_CERTS, closes, height, bytes)
    }

    /// Stores a commitment 2 certificate's bytes (protocol version 3, D-203)
    /// as [`BlockDb::put_state_cert`] stores commitment 1's, with the same
    /// retention; an epoch's proof stays commitment 1's.
    ///
    /// # Errors
    ///
    /// If the engine fails.
    pub fn put_tree_cert(&mut self, height: Height, bytes: &[u8]) -> Result<(), DbError> {
        self.put_cert(TREE_CERTS, None, height, bytes)
    }

    fn put_cert(
        &mut self,
        certs: TableDefinition<'static, u64, &'static [u8]>,
        closes: Option<u64>,
        height: Height,
        bytes: &[u8],
    ) -> Result<(), DbError> {
        self.write(Durability::Immediate, |txn| {
            if let Some(epoch) = closes {
                txn.open_table(EPOCH_PROOFS)
                    .map_err(engine)?
                    .insert(epoch, bytes)
                    .map_err(engine)?;
            }
            let mut table = txn.open_table(certs).map_err(engine)?;
            table.insert(height.get(), bytes).map_err(engine)?;
            let snapshots: std::collections::BTreeSet<u64> = txn
                .open_table(SNAPSHOTS)
                .map_err(engine)?
                .iter()
                .map_err(engine)?
                .map(|e| e.map(|(h, _)| h.value()).map_err(engine))
                .collect::<Result<_, _>>()?;
            let heights: Vec<u64> = table
                .iter()
                .map_err(engine)?
                .map(|e| e.map(|(h, _)| h.value()).map_err(engine))
                .collect::<Result<_, _>>()?;
            for old in heights.iter().rev().skip(STATE_CERTS_KEPT) {
                if !snapshots.contains(old) {
                    table.remove(*old).map_err(engine)?;
                }
            }
            Ok(())
        })
    }

    /// The stored state certificate bytes at `height`.
    ///
    /// # Errors
    ///
    /// If the engine fails.
    pub fn state_cert(&self, height: Height) -> Result<Option<Vec<u8>>, DbError> {
        self.cert_at(STATE_CERTS, height)
    }

    /// Commitment 1's certificate at `height` as this node hands it to
    /// others (D-177): the stored one, or, at a boundary whose certificate
    /// retention dropped, its epoch's proof, the same bytes (D-171, D-206).
    ///
    /// # Errors
    ///
    /// If the engine fails.
    pub fn served_state_cert(&self, height: Height) -> Result<Option<Vec<u8>>, DbError> {
        if let Some(bytes) = self.state_cert(height)? {
            return Ok(Some(bytes));
        }
        let wire = self.wire();
        let Some(epoch) = wire
            .epoch_length
            .filter(|l| {
                wire.is_v2() && *l > 0 && height.get() > 0 && height.get().is_multiple_of(*l)
            })
            .map(|l| height.get() / l - 1)
        else {
            return Ok(None);
        };
        let read = self.db.begin_read().map_err(engine)?;
        let table = read.open_table(EPOCH_PROOFS).map_err(engine)?;
        Ok(table
            .get(epoch)
            .map_err(engine)?
            .map(|b| b.value().to_vec()))
    }

    /// M9 (D-221): durably holds evidence against `offender`.
    ///
    /// # Errors
    ///
    /// If the engine fails.
    pub fn put_evidence(&mut self, offender: &[u8; 32], bytes: &[u8]) -> Result<(), DbError> {
        self.write(Durability::Immediate, |txn| {
            txn.open_table(EVIDENCE)
                .map_err(engine)?
                .insert(offender, bytes)
                .map_err(engine)?;
            Ok(())
        })
    }

    /// Forgets the evidence against `offender` (committed, or no longer
    /// acceptable).
    ///
    /// # Errors
    ///
    /// If the engine fails.
    pub fn delete_evidence(&mut self, offender: &[u8; 32]) -> Result<(), DbError> {
        self.write(Durability::Immediate, |txn| {
            txn.open_table(EVIDENCE)
                .map_err(engine)?
                .remove(offender)
                .map_err(engine)?;
            Ok(())
        })
    }

    /// Every piece of evidence held, by offender.
    ///
    /// # Errors
    ///
    /// If the engine fails.
    pub fn evidence(&self) -> Result<HeldEvidence, DbError> {
        let read = self.db.begin_read().map_err(engine)?;
        let table = read.open_table(EVIDENCE).map_err(engine)?;
        let mut out = Vec::new();
        for item in table.iter().map_err(engine)? {
            let (k, v) = item.map_err(engine)?;
            out.push((*k.value(), v.value().to_vec()));
        }
        Ok(out)
    }

    /// M9 (D-221): the state claim this node signed for `epoch ‖ height ‖
    /// commitment`, if any.
    ///
    /// # Errors
    ///
    /// If the engine fails.
    pub fn signed_claim(&self, slot: &[u8; 17]) -> Result<Option<Vec<u8>>, DbError> {
        let read = self.db.begin_read().map_err(engine)?;
        let table = read.open_table(STATE_CLAIMS).map_err(engine)?;
        Ok(table.get(slot).map_err(engine)?.map(|b| b.value().to_vec()))
    }

    /// Durably records the claim this node is about to sign for `slot`,
    /// and forgets those of epochs before `keep_from`.
    ///
    /// # Errors
    ///
    /// If the engine fails.
    pub fn put_signed_claim(
        &mut self,
        slot: &[u8; 17],
        claim: &[u8],
        keep_from: u64,
    ) -> Result<(), DbError> {
        self.write(Durability::Immediate, |txn| {
            let mut table = txn.open_table(STATE_CLAIMS).map_err(engine)?;
            let mut lower = [0u8; 17];
            lower[..8].copy_from_slice(&keep_from.to_be_bytes());
            let old: Vec<[u8; 17]> = table
                .range::<&[u8; 17]>(..&lower)
                .map_err(engine)?
                .filter_map(Result::ok)
                .map(|(k, _)| *k.value())
                .collect();
            for k in &old {
                table.remove(k).map_err(engine)?;
            }
            table.insert(slot, claim).map_err(engine)?;
            Ok(())
        })
    }

    /// The stored commitment 2 certificate bytes at `height` (D-203).
    ///
    /// # Errors
    ///
    /// If the engine fails.
    pub fn tree_cert(&self, height: Height) -> Result<Option<Vec<u8>>, DbError> {
        self.cert_at(TREE_CERTS, height)
    }

    fn cert_at(
        &self,
        certs: TableDefinition<'static, u64, &'static [u8]>,
        height: Height,
    ) -> Result<Option<Vec<u8>>, DbError> {
        let read = self.db.begin_read().map_err(engine)?;
        let table = read.open_table(certs).map_err(engine)?;
        Ok(table
            .get(height.get())
            .map_err(engine)?
            .map(|b| b.value().to_vec()))
    }

    /// The newest stored state certificate, with its height.
    ///
    /// # Errors
    ///
    /// If the engine fails.
    pub fn latest_state_cert(&self) -> Result<Option<(Height, Vec<u8>)>, DbError> {
        self.latest_cert(STATE_CERTS)
    }

    /// The newest stored commitment 2 certificate, with its height (D-203).
    ///
    /// # Errors
    ///
    /// If the engine fails.
    pub fn latest_tree_cert(&self) -> Result<Option<(Height, Vec<u8>)>, DbError> {
        self.latest_cert(TREE_CERTS)
    }

    fn latest_cert(
        &self,
        certs: TableDefinition<'static, u64, &'static [u8]>,
    ) -> Result<Option<(Height, Vec<u8>)>, DbError> {
        let read = self.db.begin_read().map_err(engine)?;
        let table = read.open_table(certs).map_err(engine)?;
        let last = table.last().map_err(engine)?;
        Ok(last.map(|(h, b)| (Height::new(h.value()), b.value().to_vec())))
    }

    /// Test-only (the `faults` feature, D-81): forgets both commitments'
    /// certificates at `height` and, at a boundary, its epoch's proof, as a
    /// node that never received them (D-206).
    ///
    /// # Errors
    ///
    /// If the engine fails.
    #[cfg(feature = "faults")]
    pub fn forget_certificates_at(&mut self, height: Height) -> Result<(), DbError> {
        let wire = self.wire();
        let closes = wire
            .epoch_length
            .filter(|l| *l > 0 && height.get() > 0 && height.get().is_multiple_of(*l))
            .map(|l| height.get() / l - 1);
        self.write(Durability::Immediate, |txn| {
            for table in [STATE_CERTS, TREE_CERTS] {
                txn.open_table(table)
                    .map_err(engine)?
                    .remove(height.get())
                    .map_err(engine)?;
            }
            if let Some(epoch) = closes {
                txn.open_table(EPOCH_PROOFS)
                    .map_err(engine)?
                    .remove(epoch)
                    .map_err(engine)?;
            }
            Ok(())
        })
    }

    /// D-171: the proof that epoch `epoch` ended: the certificate bytes at
    /// its boundary and the next epoch's set; `None` unless both are held.
    ///
    /// # Errors
    ///
    /// If the engine fails.
    pub fn epoch_link(&self, epoch: EpochNumber) -> Result<Option<StoredLink>, DbError> {
        let Some(next) = epoch
            .get()
            .checked_add(1)
            .and_then(|n| self.epochs.get(&EpochNumber::new(n)))
        else {
            return Ok(None);
        };
        let read = self.db.begin_read().map_err(engine)?;
        let table = read.open_table(EPOCH_PROOFS).map_err(engine)?;
        let Some(cert) = table.get(epoch.get()).map_err(engine)? else {
            return Ok(None);
        };
        Ok(Some((
            cert.value().to_vec(),
            entries_of(next.certs().set()),
        )))
    }

    /// D-171: plans recording epochs proven by a checkpoint offer, in
    /// order: for each, the epoch that closed, its closing block, the next
    /// epoch's set, and the boundary certificate that proves them. Epochs
    /// this store already holds must match; the first new one must be the
    /// current epoch.
    fn plan_epochs(&self, links: &[EpochLinkRecord]) -> Result<EpochPlan<H, V>, DbError> {
        let length = self.wire().epoch_length.unwrap_or(0);
        let mut plan = EpochPlan {
            validators: self.epochs.clone(),
            current: self.epoch(),
            records: Vec::new(),
            proofs: Vec::new(),
        };
        for (epoch, closing, next, cert) in links {
            let next_epoch = EpochNumber::new(epoch.get() + 1);
            let set = ValidatorSet::try_new(
                next_epoch,
                next.clone(),
                &HashedIds(self.validator.hasher()),
            )
            .map_err(|e| corrupt(format_args!("epoch {next_epoch} set: {e}")))?;
            if *epoch < plan.current {
                // Already held: it must be the same proof.
                let held = plan
                    .validators
                    .get(&next_epoch)
                    .ok_or(DbError::UnknownEpoch(next_epoch))?;
                if held.certs().root() != *closing
                    || entries_of(held.certs().set()) != entries_of(&set)
                {
                    return Err(DbError::ConflictingEpoch(*epoch));
                }
                continue;
            }
            // A gap: the epoch is not yet held.
            let this = plan
                .validators
                .get(epoch)
                .ok_or(DbError::UnknownEpoch(*epoch))?;
            let closed = EpochRecord {
                closing: Some(*closing),
                ..EpochRecord::open(*epoch, length, entries_of(this.certs().set()))
            };
            let opened = EpochRecord::open(next_epoch, length, entries_of(&set));
            plan.records
                .push((epoch.get(), closed.to_canonical_bytes()));
            plan.records
                .push((next_epoch.get(), opened.to_canonical_bytes()));
            plan.proofs.push((epoch.get(), cert.clone()));
            let validator = self.validator.for_epoch(&set, *closing);
            plan.validators.insert(next_epoch, validator);
            plan.current = next_epoch;
        }
        Ok(plan)
    }

    /// Replaces the finalized history with a certified checkpoint (D-130):
    /// `blocks`, a contiguous finalized range whose last block `proof`
    /// proves final, becomes the whole finalized chain; `snapshot` (at
    /// `snapshot_height`, inside the range) and `cert` are stored with it,
    /// and on protocol version 3 `tree_cert`, the commitment 2 certificate
    /// at the same height (D-203).
    /// Everything older, pending blocks, and other snapshots and
    /// certificates are dropped, in one durable transaction.
    ///
    /// The caller has verified the certificate and that the snapshot
    /// recomputes to its root; this checks the range and the proof.
    ///
    /// # Errors
    ///
    /// If the range is empty, not contiguous, does not end at the proof's
    /// tip, does not reach above the current tip, or the engine fails; for
    /// `epochs` as [`DbError::ConflictingEpoch`] or [`DbError::UnknownEpoch`]
    /// say. The epochs (D-171) are recorded in the same transaction.
    #[allow(clippy::too_many_arguments)]
    pub fn install_base(
        &mut self,
        epochs: &[EpochLinkRecord],
        blocks: &[ValidatedBlock],
        proof: &CommitProof,
        snapshot_height: Height,
        snapshot: &[u8],
        cert: &[u8],
        tree_cert: Option<&[u8]>,
    ) -> Result<(), DbError> {
        let (Some(first), Some(last)) = (blocks.first(), blocks.last()) else {
            return Err(DbError::NotRetained {
                from: snapshot_height,
                to: snapshot_height,
            });
        };
        let contiguous = blocks.windows(2).all(|w| {
            w[1].header().parent_id == w[0].id()
                && Some(w[1].height()) == w[0].height().checked_next()
        });
        if !contiguous
            || !proof.proves(&last.id())
            || last.height() <= self.tip.height
            || snapshot_height < first.height()
            || snapshot_height > last.height()
        {
            return Err(DbError::BadProof { tip: last.id() });
        }
        let plan = self.plan_epochs(epochs)?;
        let proof_bytes = encode_proof(proof);
        let tip = last.as_parent();
        let mut tip_record = tip.height.get().to_be_bytes().to_vec();
        tip_record.extend_from_slice(key(&tip.id));
        let encoded: Vec<(u64, BlockId, Vec<u8>)> = blocks
            .iter()
            .map(|b| (b.height().get(), b.id(), b.to_block().to_canonical_bytes()))
            .collect();
        self.write(Durability::Immediate, |txn| {
            for table in [BLOCKS, QCS] {
                let mut t = txn.open_table(table).map_err(engine)?;
                t.retain(|_, _| false).map_err(engine)?;
            }
            txn.open_table(PENDING)
                .map_err(engine)?
                .retain(|_, _| false)
                .map_err(engine)?;
            txn.open_table(FINALIZED)
                .map_err(engine)?
                .retain(|_, _| false)
                .map_err(engine)?;
            for table in [PROOFS, SNAPSHOTS, STATE_CERTS, TREE_CERTS] {
                txn.open_table(table)
                    .map_err(engine)?
                    .retain(|_, _| false)
                    .map_err(engine)?;
            }
            let mut blocks_t = txn.open_table(BLOCKS).map_err(engine)?;
            let mut finalized = txn.open_table(FINALIZED).map_err(engine)?;
            for (height, id, bytes) in &encoded {
                blocks_t.insert(key(id), bytes.as_slice()).map_err(engine)?;
                finalized.insert(*height, key(id)).map_err(engine)?;
            }
            txn.open_table(PROOFS)
                .map_err(engine)?
                .insert(tip.height.get(), proof_bytes.as_slice())
                .map_err(engine)?;
            txn.open_table(SNAPSHOTS)
                .map_err(engine)?
                .insert(snapshot_height.get(), snapshot)
                .map_err(engine)?;
            txn.open_table(STATE_CERTS)
                .map_err(engine)?
                .insert(snapshot_height.get(), cert)
                .map_err(engine)?;
            if let Some(tree_cert) = tree_cert {
                txn.open_table(TREE_CERTS)
                    .map_err(engine)?
                    .insert(snapshot_height.get(), tree_cert)
                    .map_err(engine)?;
            }
            txn.open_table(META)
                .map_err(engine)?
                .insert(TIP, tip_record.as_slice())
                .map_err(engine)?;
            let mut table = txn.open_table(EPOCHS).map_err(engine)?;
            for (epoch, bytes) in &plan.records {
                table.insert(*epoch, bytes.as_slice()).map_err(engine)?;
            }
            let mut table = txn.open_table(EPOCH_PROOFS).map_err(engine)?;
            for (epoch, bytes) in &plan.proofs {
                table.insert(*epoch, bytes.as_slice()).map_err(engine)?;
            }
            Ok(())
        })?;
        self.pending.clear();
        self.tip = tip;
        if let Some(validator) = plan.validators.get(&plan.current) {
            self.validator = validator.clone();
        }
        self.epochs = plan.validators;
        self.root_tip();
        Ok(())
    }

    pub fn is_failed(&self) -> bool {
        self.failed
    }

    /// Stored blocks not yet final.
    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }

    fn is_stored(&self, id: &BlockId) -> Result<bool, DbError> {
        if *id == self.validator.certs().genesis_id() || self.pending.contains_key(id) {
            return Ok(true);
        }
        let read = self.db.begin_read().map_err(engine)?;
        let blocks = read.open_table(BLOCKS).map_err(engine)?;
        Ok(blocks.get(key(id)).map_err(engine)?.is_some())
    }

    fn finalized_height_of(&self, id: &BlockId) -> Result<Option<Height>, DbError> {
        let Some(block) = self.read_block(id)? else {
            return Ok(None);
        };
        let height = block.header.height;
        Ok((self.finalized_at(height)? == Some(*id)).then_some(height))
    }
}

impl<H: Hasher, V: Verifier> BlockStore for BlockDb<H, V> {
    type Error = DbError;

    fn get(&self, id: &BlockId) -> Result<Option<ValidatedBlock>, DbError> {
        if let Some(block) = self.pending.get(id) {
            return Ok(Some(block.clone()));
        }
        let Some(height) = self.finalized_height_of(id)? else {
            return Ok(None);
        };
        let (mut blocks, _) = self.range(height, height)?;
        blocks.truncate(1);
        Ok(blocks.pop())
    }

    fn insert_validated(&mut self, block: ValidatedBlock) -> Result<(), DbError> {
        let id = block.id();
        let parent = block.header().parent_id;
        if !self.is_stored(&parent)? {
            return Err(DbError::MissingParent(id));
        }
        if self.is_stored(&id)? {
            return Ok(());
        }
        let bytes = block.to_block().to_canonical_bytes();
        let height = block.height().get();
        self.write(Durability::None, |txn| {
            txn.open_table(BLOCKS)
                .map_err(engine)?
                .insert(key(&id), bytes.as_slice())
                .map_err(engine)?;
            txn.open_table(PENDING)
                .map_err(engine)?
                .insert(key(&id), height)
                .map_err(engine)?;
            Ok(())
        })?;
        crashpoint::hit("store.insert.after_commit");
        self.pending.insert(id, block);
        Ok(())
    }

    fn index_qc(&mut self, qc: VerifiedQc) -> Result<(), DbError> {
        let id = qc.block_id();
        if id == self.validator.certs().genesis_id() || !self.is_stored(&id)? {
            return Err(DbError::UnknownBlock(id));
        }
        if self.qc_for(&id)?.is_some_and(|q| q.view() >= qc.view()) {
            return Ok(());
        }
        let bytes = qc.qc().to_canonical_bytes();
        self.write(Durability::None, |txn| {
            txn.open_table(QCS)
                .map_err(engine)?
                .insert(key(&id), bytes.as_slice())
                .map_err(engine)?;
            Ok(())
        })
    }

    fn qc_for(&self, id: &BlockId) -> Result<Option<VerifiedQc>, DbError> {
        let read = self.db.begin_read().map_err(engine)?;
        let qcs = read.open_table(QCS).map_err(engine)?;
        let Some(bytes) = qcs.get(key(id)).map_err(engine)? else {
            return Ok(None);
        };
        let qc = self.decode_qc(bytes.value())?;
        if qc.block_id() != *id {
            return Err(corrupt(format_args!("QC filed under {id}")));
        }
        Ok(Some(qc))
    }

    fn finalize(
        &mut self,
        commit: CommitId,
        blocks: &[BlockId],
        proof: CommitProof,
    ) -> Result<(), DbError> {
        let _ = commit;
        let mut tip = self.tip;
        let mut batch = Vec::with_capacity(blocks.len());
        for id in blocks {
            let block = self.pending.get(id).ok_or(DbError::UnknownBlock(*id))?;
            if block.header().parent_id != tip.id
                || Some(block.height()) != tip.height.checked_next()
            {
                return Err(DbError::NotExtendingFinalized { block: *id });
            }
            tip = block.as_parent();
            batch.push((tip.height.get(), *id));
        }
        if blocks.is_empty() {
            return Ok(());
        }
        if !proof.proves(&tip.id) {
            return Err(DbError::BadProof { tip: tip.id });
        }
        let proof_bytes = encode_proof(&proof);
        let mut tip_record = tip.height.get().to_be_bytes().to_vec();
        tip_record.extend_from_slice(key(&tip.id));
        crashpoint::hit("store.finalize.before_commit");
        self.write(Durability::Immediate, |txn| {
            let mut finalized = txn.open_table(FINALIZED).map_err(engine)?;
            let mut pending = txn.open_table(PENDING).map_err(engine)?;
            for (height, id) in &batch {
                finalized.insert(*height, key(id)).map_err(engine)?;
                pending.remove(key(id)).map_err(engine)?;
            }
            txn.open_table(PROOFS)
                .map_err(engine)?
                .insert(tip.height.get(), proof_bytes.as_slice())
                .map_err(engine)?;
            txn.open_table(META)
                .map_err(engine)?
                .insert(TIP, tip_record.as_slice())
                .map_err(engine)?;
            Ok(())
        })?;
        crashpoint::hit("store.finalize.after_commit");
        for (_, id) in &batch {
            self.pending.remove(id);
        }
        self.tip = tip;
        Ok(())
    }

    fn commit_proof(&self, height: Height) -> Result<Option<CommitProof>, DbError> {
        self.read_proof(height)
    }

    fn finalized_tip(&self) -> Result<(Height, BlockId), DbError> {
        Ok((self.tip.height, self.tip.id))
    }

    fn finalized_at(&self, height: Height) -> Result<Option<BlockId>, DbError> {
        if height == Height::ZERO {
            return Ok(Some(self.validator.certs().genesis_id()));
        }
        let read = self.db.begin_read().map_err(engine)?;
        let finalized = read.open_table(FINALIZED).map_err(engine)?;
        Ok(finalized
            .get(height.get())
            .map_err(engine)?
            .map(|id| block_id(id.value())))
    }

    fn finalized_range(
        &self,
        from: Height,
        to: Height,
    ) -> Result<Option<Vec<ValidatedBlock>>, DbError> {
        // A range stops at an epoch's boundary: read on in the next epoch.
        let mut out = Vec::new();
        let mut next = from;
        while next <= to {
            match self.range(next, to) {
                Ok((blocks, _)) => {
                    let Some(last) = blocks.last().map(ValidatedBlock::height) else {
                        return Ok(None);
                    };
                    out.extend(blocks.into_iter().filter(|b| b.height() <= to));
                    next = last.checked_next().unwrap_or(last);
                    if last >= to {
                        break;
                    }
                }
                Err(DbError::NotRetained { .. }) => return Ok(None),
                Err(e) => return Err(e),
            }
        }
        Ok(Some(out))
    }

    fn prune(&mut self, retain_from: Height) -> Result<usize, DbError> {
        let tip = self.tip.height;
        if retain_from > tip {
            return Err(DbError::PruneAboveFinalized { retain_from, tip });
        }
        let stale: Vec<BlockId> = self
            .pending
            .values()
            .filter(|b| b.height() <= tip)
            .map(ValidatedBlock::id)
            .collect();
        let mut removed = stale.len();
        self.write(Durability::None, |txn| {
            let mut blocks = txn.open_table(BLOCKS).map_err(engine)?;
            let mut pending = txn.open_table(PENDING).map_err(engine)?;
            let mut qcs = txn.open_table(QCS).map_err(engine)?;
            let mut finalized = txn.open_table(FINALIZED).map_err(engine)?;
            for id in &stale {
                blocks.remove(key(id)).map_err(engine)?;
                pending.remove(key(id)).map_err(engine)?;
                qcs.remove(key(id)).map_err(engine)?;
            }
            let old: Vec<(u64, BlockId)> = finalized
                .range(1..retain_from.get())
                .map_err(engine)?
                .map(|e| {
                    e.map(|(h, id)| (h.value(), block_id(id.value())))
                        .map_err(engine)
                })
                .collect::<Result<_, _>>()?;
            for (height, id) in &old {
                finalized.remove(*height).map_err(engine)?;
                blocks.remove(key(id)).map_err(engine)?;
                qcs.remove(key(id)).map_err(engine)?;
            }
            removed += old.len();
            txn.open_table(PROOFS)
                .map_err(engine)?
                .retain_in(..retain_from.get(), |_, _| false)
                .map_err(engine)?;
            Ok(())
        })?;
        for id in &stale {
            self.pending.remove(id);
        }
        Ok(removed)
    }
}
