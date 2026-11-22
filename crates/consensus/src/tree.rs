//! The block tree: validated blocks above a pruning root, the certificate
//! index with `high_qc` (T1), orphans awaiting ancestors, and bounded fetches.
//!
//! Only two kinds of block ever enter, so unsigned data cannot fill memory or
//! trigger fetches:
//!
//! - **Proposed:** the round leader's signature is checked first. At most one
//!   unrequested block per round is kept, so an equivocating leader costs one
//!   slot.
//! - **Wanted:** a fetched block is accepted only if its ID is wanted, and an ID
//!   is wanted only when a verified certificate vouches for it: an observed QC,
//!   or the verified `justify` of a buffered child. Every wanted ID is therefore
//!   a block that a quorum signed.
//!
//! A block that cannot extend the committed tip is refused, and missing
//! ancestry is fetched, never assumed.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use sagittarius_safety::HaltEvidence;
use sagittarius_types::{
    Block, BlockError, BlockId, BlockValidator, CertError, FetchId, Hasher, Height, ParentRef,
    Proposal, ProposalError, ProtocolLimits, Round, SignedProposal, ValidatedBlock,
    ValidatedProposal, ValidatorId, VerifiedParent, VerifiedQc, Verifier,
};

use crate::orphans::{Orphan, OrphanItem, OrphanPool};
use crate::reputation::{Activity, ChainMeta, ProposerRule};

/// Resource bounds of the tree (decision D-40).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TreeLimits {
    /// Blocks buffered while their parent is missing.
    pub max_orphans: usize,
    /// Encoded bytes of all buffered orphans.
    pub max_orphan_bytes: usize,
    /// Fetches in flight; further wanted IDs wait in order.
    pub max_fetches: usize,
    /// Unrequested blocks kept per round (stored or buffered). Wanted blocks
    /// are not counted against it.
    pub max_unrequested_per_round: usize,
}

impl TreeLimits {
    /// Room for two full ancestor responses of orphans, 64 MiB of them, eight
    /// fetches, and one proposal per round.
    pub fn for_protocol(limits: &ProtocolLimits) -> Self {
        Self {
            max_orphans: usize::try_from(limits.max_sync_blocks)
                .unwrap_or(usize::MAX)
                .saturating_mul(2),
            max_orphan_bytes: 64 * 1024 * 1024,
            max_fetches: 8,
            max_unrequested_per_round: 1,
        }
    }
}

/// Ask peers for `block_id` and its ancestors (a `SyncKind::Ancestors` request).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FetchRequest {
    pub id: FetchId,
    pub block_id: BlockId,
}

/// Why a block did not enter the tree. Nothing about the tree changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rejection {
    /// Already stored or buffered.
    Duplicate,
    /// A fetched block nobody asked for.
    Unrequested,
    InvalidProposal(ProposalError),
    InvalidBlock(BlockError),
    /// A buffered block's `justify` does not certify its parent.
    BadJustify(CertError),
    /// The parent would be at or below the pruning root but is not the root.
    NotAboveRoot {
        height: Height,
        root: Height,
    },
    /// The block does not descend from the committed tip.
    ConflictsWithCommitted,
    /// The round already holds its unrequested block.
    RoundFull(Round),
    /// The orphan pool is at its block or byte limit.
    PoolFull,
}

impl fmt::Display for Rejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Duplicate => write!(f, "duplicate block"),
            Self::Unrequested => write!(f, "fetched block was not requested"),
            Self::InvalidProposal(e) => write!(f, "invalid proposal: {e}"),
            Self::InvalidBlock(e) => write!(f, "invalid block: {e}"),
            Self::BadJustify(e) => write!(f, "justify does not certify the parent: {e}"),
            Self::NotAboveRoot { height, root } => {
                write!(
                    f,
                    "block at height {height} cannot attach above root at {root}"
                )
            }
            Self::ConflictsWithCommitted => write!(f, "block conflicts with the committed tip"),
            Self::RoundFull(r) => write!(f, "round {r} already holds a block"),
            Self::PoolFull => write!(f, "orphan pool is full"),
        }
    }
}

/// What one call changed. Fields are in the order things happened.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TreeEvents {
    /// Newly stored blocks, every parent before its children.
    pub inserted: Vec<BlockId>,
    /// Proposals whose blocks are now stored and fully validated (ready for V1).
    pub proposals: Vec<ValidatedProposal>,
    /// New fetch requests.
    pub fetches: Vec<FetchRequest>,
    /// Blocks that became both stored and certified (by the QC indexed for
    /// their round) during the call, in the order it happened. The commit
    /// check C1 runs on each.
    pub certified: Vec<BlockId>,
    /// `high_qc` rose during the call.
    pub high_qc_raised: bool,
    /// Two QCs for one view and different blocks (H1).
    pub conflict: Option<HaltEvidence>,
    pub rejected: Vec<(BlockId, Rejection)>,
}

/// `commit_path` could not produce a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathError {
    /// This ancestor is not stored; fetch it and retry.
    Missing(BlockId),
    /// The block is not a descendant of the committed tip (H1 if certified).
    ConflictsWithCommitted,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Stored {
    block: ValidatedBlock,
    /// D-103: the chain's activity after this block.
    activity: Activity,
    children: BTreeSet<BlockId>,
    /// True if it came in unrequested and counts against its round's cap.
    unrequested: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Want {
    fetch: Option<FetchId>,
    /// Queue position for fetching.
    order: u64,
    /// Known lower bounds that let pruning drop stale wants.
    round: Option<Round>,
    height: Option<Height>,
}

/// Validated blocks above a pruning root, rooted at genesis initially.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockTree {
    limits: TreeLimits,
    /// Oldest retained block: genesis, or a finalized block after pruning.
    root: ParentRef,
    /// D-103: the root's proposer and activity (genesis: none, empty).
    root_meta: ChainMeta,
    committed: ParentRef,
    /// Every stored block, the root included unless it is genesis.
    blocks: BTreeMap<BlockId, Stored>,
    /// Children of the genesis root (genesis itself is not a `ValidatedBlock`).
    root_children: BTreeSet<BlockId>,
    /// The first QC seen per view, for conflict detection.
    qcs: BTreeMap<Round, VerifiedQc>,
    high_qc: VerifiedParent,
    /// Blocks whose proposal has been reported.
    proposed: BTreeSet<BlockId>,
    orphans: OrphanPool,
    wanted: BTreeMap<BlockId, Want>,
    next_order: u64,
    /// `None` once every fetch ID is used; no more fetches are issued.
    next_fetch: Option<FetchId>,
}

impl BlockTree {
    pub fn new(genesis_id: BlockId, limits: TreeLimits) -> Self {
        Self::rooted_at(genesis_id, ParentRef::genesis(genesis_id), limits)
    }

    /// A tree whose root and committed tip is `root`, a finalized block known
    /// from the finality record (restart). Blocks below it are never stored.
    pub fn rooted_at(genesis_id: BlockId, root: ParentRef, limits: TreeLimits) -> Self {
        Self::rooted_at_epoch(VerifiedParent::Genesis { genesis_id }, root, limits)
    }

    /// A tree for an epoch whose first block is justified by `root_cert`
    /// (genesis, or the epoch start, D-166), with finalized tip `root`.
    pub fn rooted_at_epoch(root_cert: VerifiedParent, root: ParentRef, limits: TreeLimits) -> Self {
        Self {
            limits,
            root,
            root_meta: ChainMeta {
                height: root.height,
                ..ChainMeta::default()
            },
            committed: root,
            blocks: BTreeMap::new(),
            root_children: BTreeSet::new(),
            qcs: BTreeMap::new(),
            high_qc: root_cert,
            proposed: BTreeSet::new(),
            orphans: OrphanPool::default(),
            wanted: BTreeMap::new(),
            next_order: 0,
            next_fetch: Some(FetchId::new(1)),
        }
    }

    // ----- queries -------------------------------------------------------

    /// D-103: sets the root's proposer and activity after a restart, from
    /// the last finalized blocks (see [`Activity::from_chain`]).
    pub fn set_root_meta(&mut self, proposer: Option<ValidatorId>, activity: Activity) {
        self.root_meta = ChainMeta {
            height: self.root.height,
            proposer,
            activity,
        };
    }

    /// What the on-track leader of the view after block `id` depends on
    /// (D-102); `None` if the block is neither stored nor the root.
    pub fn chain_meta(&self, id: &BlockId) -> Option<ChainMeta> {
        if let Some(s) = self.blocks.get(id) {
            return Some(ChainMeta {
                height: s.block.height(),
                proposer: Some(s.block.header().proposer),
                activity: s.activity.clone(),
            });
        }
        (*id == self.root.id).then(|| self.root_meta.clone())
    }

    pub fn limits(&self) -> &TreeLimits {
        &self.limits
    }

    pub fn root(&self) -> ParentRef {
        self.root
    }

    pub fn committed(&self) -> ParentRef {
        self.committed
    }

    /// The highest-ranked certificate observed (T1).
    pub fn high_qc(&self) -> &VerifiedParent {
        &self.high_qc
    }

    pub fn get(&self, id: &BlockId) -> Option<&ValidatedBlock> {
        self.blocks.get(id).map(|s| &s.block)
    }

    /// The facts a child of `id` must agree with, if `id` is the root or stored.
    pub fn parent_ref(&self, id: &BlockId) -> Option<ParentRef> {
        if *id == self.root.id {
            return Some(self.root);
        }
        self.get(id).map(ValidatedBlock::as_parent)
    }

    /// The QC indexed for `id`'s round, if it certifies `id`.
    pub fn certificate(&self, id: &BlockId) -> Option<&VerifiedQc> {
        let round = self.get(id)?.round();
        self.qcs.get(&round).filter(|qc| qc.block_id() == *id)
    }

    /// The QC indexed for `view`.
    pub fn qc_for_view(&self, view: Round) -> Option<&VerifiedQc> {
        self.qcs.get(&view)
    }

    /// Stored block IDs in ID order.
    pub fn block_ids(&self) -> impl Iterator<Item = BlockId> + '_ {
        self.blocks.keys().copied()
    }

    pub fn len(&self) -> usize {
        self.blocks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    pub fn orphan_count(&self) -> usize {
        self.orphans.len()
    }

    pub fn orphan_bytes(&self) -> usize {
        self.orphans.bytes()
    }

    pub fn is_orphan(&self, id: &BlockId) -> bool {
        self.orphans.get(id).is_some()
    }

    pub fn is_wanted(&self, id: &BlockId) -> bool {
        self.wanted.contains_key(id)
    }

    /// Fetches currently in flight.
    pub fn fetches_in_flight(&self) -> usize {
        self.wanted.values().filter(|w| w.fetch.is_some()).count()
    }

    pub fn children(&self, id: &BlockId) -> Vec<BlockId> {
        if *id == self.root.id && !self.blocks.contains_key(id) {
            return self.root_children.iter().copied().collect();
        }
        self.blocks
            .get(id)
            .map(|s| s.children.iter().copied().collect())
            .unwrap_or_default()
    }

    /// The ancestor of `id` (or `id` itself) at `height`. `None` if `id` or an
    /// ancestor on the way is not stored, or `height` is above `id`.
    pub fn ancestor_at(&self, id: &BlockId, height: Height) -> Option<BlockId> {
        let mut current = *id;
        loop {
            let current_height = if current == self.root.id {
                self.root.height
            } else {
                self.get(&current)?.height()
            };
            if current_height == height {
                return Some(current);
            }
            if current_height < height || current == self.root.id {
                return None;
            }
            current = self.get(&current)?.header().parent_id;
        }
    }

    /// Whether `ancestor` is `descendant` or one of its ancestors. `None` if
    /// either is unknown.
    pub fn is_ancestor(&self, ancestor: &BlockId, descendant: &BlockId) -> Option<bool> {
        let height = self.parent_ref(ancestor)?.height;
        self.parent_ref(descendant)?;
        Some(self.ancestor_at(descendant, height) == Some(*ancestor))
    }

    /// Stored ancestors of `id`, newest first, from `id` down to the root
    /// (exclusive). Bounded by the stored height range.
    pub fn ancestors(&self, id: &BlockId) -> Vec<&ValidatedBlock> {
        let mut out = Vec::new();
        let mut current = *id;
        while current != self.root.id {
            let Some(block) = self.get(&current) else {
                break;
            };
            out.push(block);
            current = block.header().parent_id;
        }
        out
    }

    /// Whether `id` descends from (or is) the committed tip. `None` if unknown.
    pub fn extends_committed(&self, id: &BlockId) -> Option<bool> {
        self.is_ancestor(&self.committed.id, id)
    }

    /// The blocks that committing `id` would finalize, in ascending height:
    /// from just above the committed tip up to `id` (C1).
    pub fn commit_path(&self, id: &BlockId) -> Result<Vec<BlockId>, PathError> {
        let mut path = Vec::new();
        let mut current = *id;
        loop {
            if current == self.committed.id {
                path.reverse();
                return Ok(path);
            }
            let block = self.get(&current).ok_or(PathError::Missing(current))?;
            if block.height() <= self.committed.height {
                return Err(PathError::ConflictsWithCommitted);
            }
            path.push(current);
            current = block.header().parent_id;
        }
    }

    // ----- inputs --------------------------------------------------------

    /// A proposal for `leader(round)`. The leader signature is checked first;
    /// with the parent known the proposal is fully validated and stored,
    /// otherwise it is buffered and its parent fetched.
    pub fn receive_proposal<H: Hasher, V: Verifier>(
        &mut self,
        proposal: Proposal,
        rule: &dyn ProposerRule,
        validator: &BlockValidator<H, V>,
    ) -> TreeEvents {
        let mut events = TreeEvents::default();
        let claimed = validator.block_id(&proposal.block.header);
        // D-102: with `TC_{v-1}` the D-13 leader or its backup proposes,
        // checked now; on track, the leader depends on the parent, checked
        // once it is known.
        let round = proposal.block.header.round;
        let proposer = proposal.block.header.proposer;
        let expected = proposal.entry_tc.is_some().then(|| {
            let backup = rule.backup(round);
            if proposer == backup {
                backup
            } else {
                rule.d13(round)
            }
        });
        let signed = match validator.verify_proposal_signer(proposal, expected) {
            Ok(signed) => signed,
            Err(e) => {
                events
                    .rejected
                    .push((claimed, Rejection::InvalidProposal(e)));
                return events;
            }
        };
        let id = signed.block_id();
        if let Some(stored) = self.blocks.get(&id) {
            let parent = stored.block.header().parent_id;
            match self.parent_ref(&parent) {
                Some(parent_ref) if !self.proposed.contains(&id) => {
                    if let Err(e) = self.check_on_track(&signed, rule) {
                        events.rejected.push((id, Rejection::InvalidProposal(e)));
                        return events;
                    }
                    match validator.validate_signed_proposal(signed, &parent_ref) {
                        Ok(valid) => {
                            self.proposed.insert(id);
                            events.proposals.push(valid);
                        }
                        Err(e) => events.rejected.push((id, Rejection::InvalidProposal(e))),
                    }
                }
                _ => events.rejected.push((id, Rejection::Duplicate)),
            }
            return events;
        }
        if self.orphans.get(&id).is_some() {
            self.orphans.upgrade(&id, signed);
            events.rejected.push((id, Rejection::Duplicate));
            return events;
        }
        let header = signed.proposal().block.header.clone();
        if let Err(rejection) = self.check_attachable(&header.parent_id, header.height) {
            events.rejected.push((id, rejection));
            return events;
        }
        let wanted = self.wanted.contains_key(&id);
        if !wanted
            && self.unrequested_in_round(header.round) >= self.limits.max_unrequested_per_round
        {
            events
                .rejected
                .push((id, Rejection::RoundFull(header.round)));
            return events;
        }
        if let Some(parent) = self.parent_ref(&header.parent_id) {
            if let Err(e) = self.check_on_track(&signed, rule) {
                events.rejected.push((id, Rejection::InvalidProposal(e)));
                return events;
            }
            match validator.validate_signed_proposal(signed, &parent) {
                Ok(valid) => {
                    let block = valid.block().clone();
                    self.store(block, Some(valid), !wanted, rule, validator, &mut events);
                }
                Err(e) => events.rejected.push((id, Rejection::InvalidProposal(e))),
            }
        } else {
            self.buffer(id, Orphan::proposal(signed), validator, &mut events);
        }
        self.issue_fetches(&mut events);
        events
    }

    /// Blocks returned for fetches. Only wanted IDs are accepted; they are
    /// processed newest first, so an ancestor response connects in one pass.
    pub fn receive_fetched<H: Hasher, V: Verifier>(
        &mut self,
        blocks: Vec<Block>,
        rule: &dyn ProposerRule,
        validator: &BlockValidator<H, V>,
    ) -> TreeEvents {
        let mut events = TreeEvents::default();
        let mut blocks: Vec<(BlockId, Block)> = blocks
            .into_iter()
            .map(|b| (validator.block_id(&b.header), b))
            .collect();
        blocks.sort_by(|(a_id, a), (b_id, b)| {
            b.header.height.cmp(&a.header.height).then(a_id.cmp(b_id))
        });
        for (id, block) in blocks {
            if self.blocks.contains_key(&id) || self.orphans.get(&id).is_some() {
                events.rejected.push((id, Rejection::Duplicate));
                continue;
            }
            if !self.wanted.contains_key(&id) {
                events.rejected.push((id, Rejection::Unrequested));
                continue;
            }
            if let Err(rejection) =
                self.check_attachable(&block.header.parent_id, block.header.height)
            {
                self.unwant(&id);
                events.rejected.push((id, rejection));
                continue;
            }
            if let Some(parent) = self.parent_ref(&block.header.parent_id) {
                match validator.validate_block(block, &parent) {
                    Ok(valid) => self.store(valid, None, false, rule, validator, &mut events),
                    Err(e) => events.rejected.push((id, Rejection::InvalidBlock(e))),
                }
            } else {
                self.buffer(id, Orphan::block(block), validator, &mut events);
            }
        }
        self.issue_fetches(&mut events);
        events
    }

    /// A committed range from sync (D-60): blocks that must chain, in height
    /// order, from a stored block or the root. They are stored as requested
    /// blocks; the first that does not attach or validate ends the range. The
    /// caller has verified the child's QC, and C1 decides what commits.
    pub fn receive_committed<H: Hasher, V: Verifier>(
        &mut self,
        mut blocks: Vec<Block>,
        rule: &dyn ProposerRule,
        validator: &BlockValidator<H, V>,
    ) -> TreeEvents {
        let mut events = TreeEvents::default();
        blocks.sort_by_key(|b| b.header.height);
        for block in blocks {
            let id = validator.block_id(&block.header);
            if self.blocks.contains_key(&id) {
                continue;
            }
            let Some(parent) = self.parent_ref(&block.header.parent_id) else {
                events.rejected.push((id, Rejection::Unrequested));
                break;
            };
            match validator.validate_block(block, &parent) {
                Ok(valid) => self.store(valid, None, false, rule, validator, &mut events),
                Err(e) => {
                    events.rejected.push((id, Rejection::InvalidBlock(e)));
                    break;
                }
            }
            if !self.blocks.contains_key(&id) {
                break;
            }
        }
        events
    }

    /// T1 for a certificate observed outside a block (vote collection,
    /// `NewView`, sync): index it, raise `high_qc`, detect a conflicting QC
    /// for the same view, and want its block if it is not stored.
    pub fn observe_qc(&mut self, qc: &VerifiedQc) -> TreeEvents {
        let mut events = TreeEvents::default();
        self.index_qc(qc, &mut events);
        self.issue_fetches(&mut events);
        events
    }

    /// The fetch got no usable answer. Its block is queued again behind the
    /// others and fetches are reissued within the limit.
    pub fn fetch_failed(&mut self, fetch: FetchId) -> TreeEvents {
        let mut events = TreeEvents::default();
        let order = self.take_order();
        if let Some(want) = self.wanted.values_mut().find(|w| w.fetch == Some(fetch)) {
            want.fetch = None;
            want.order = order;
        }
        self.issue_fetches(&mut events);
        events
    }

    /// Moves the committed tip to `id` (after its finality record is durable)
    /// and returns the newly committed blocks in ascending height.
    pub fn mark_committed(&mut self, id: &BlockId) -> Result<Vec<BlockId>, PathError> {
        let path = self.commit_path(id)?;
        if let Some(tip) = self.parent_ref(id) {
            self.committed = tip;
        }
        Ok(path)
    }

    /// Drops every block that does not descend from the committed tip, and
    /// committed blocks below `retain_from`, except that blocks in `keep` (the
    /// locked block and the `high_qc` block, say) and their committed
    /// ancestors down to them are retained. The oldest retained committed
    /// block becomes the new root. Returns the number of blocks removed.
    pub fn prune(&mut self, retain_from: Height, keep: &[BlockId]) -> usize {
        let mut height = retain_from.min(self.committed.height);
        for id in keep {
            if self.is_ancestor(id, &self.committed.id) == Some(true)
                && let Some(kept) = self.parent_ref(id)
            {
                height = height.min(kept.height);
            }
        }
        let height = height.max(self.root.height);
        let Some(new_root) = self
            .ancestor_at(&self.committed.id, height)
            .and_then(|id| self.parent_ref(&id))
        else {
            return 0;
        };

        // The committed chain from the new root up to the tip, and every
        // descendant of the tip. Forks off the committed chain are dropped.
        let mut keep_set = BTreeSet::new();
        let mut current = self.committed.id;
        loop {
            keep_set.insert(current);
            if current == new_root.id {
                break;
            }
            match self.get(&current) {
                Some(block) => current = block.header().parent_id,
                None => break,
            }
        }
        let mut stack = self.children(&self.committed.id);
        while let Some(id) = stack.pop() {
            if keep_set.insert(id) {
                stack.extend(self.children(&id));
            }
        }
        let before = self.blocks.len();
        self.blocks.retain(|id, _| keep_set.contains(id));
        for stored in self.blocks.values_mut() {
            stored.children.retain(|c| keep_set.contains(c));
        }
        if new_root.id != self.root.id {
            self.root_children.clear();
        }
        self.root_children.retain(|c| keep_set.contains(c));
        self.root = new_root;
        self.proposed.retain(|id| keep_set.contains(id));
        self.qcs = self.qcs.split_off(&new_root.round);
        // Anything at or below the committed tip that is not stored conflicts.
        let tip = self.committed;
        self.orphans
            .retain(|o| o.height.get().saturating_sub(1) > tip.height.get());
        self.wanted.retain(|_, w| {
            w.round.is_none_or(|r| r > tip.round) && w.height.is_none_or(|h| h > tip.height)
        });
        before - self.blocks.len()
    }

    // ----- internals -----------------------------------------------------

    /// A block at `height` with parent `parent` can attach above the root
    /// and does not conflict with the committed tip as far as is known.
    fn check_attachable(&self, parent: &BlockId, height: Height) -> Result<(), Rejection> {
        let parent_height = Height::new(height.get().saturating_sub(1));
        if let Some(parent_ref) = self.parent_ref(parent) {
            if parent_ref.height >= self.committed.height {
                return match self.ancestor_at(parent, self.committed.height) {
                    Some(a) if a == self.committed.id => Ok(()),
                    _ => Err(Rejection::ConflictsWithCommitted),
                };
            }
            // Parent below the committed tip: only the committed chain itself
            // continues, and its next block is already stored.
            return Err(Rejection::ConflictsWithCommitted);
        }
        if parent_height <= self.committed.height {
            return Err(if parent_height <= self.root.height {
                Rejection::NotAboveRoot {
                    height,
                    root: self.root.height,
                }
            } else {
                Rejection::ConflictsWithCommitted
            });
        }
        Ok(())
    }

    fn unrequested_in_round(&self, round: Round) -> usize {
        let stored = self
            .blocks
            .values()
            .filter(|s| s.unrequested && s.block.round() == round)
            .count();
        stored + self.orphans.in_round(round)
    }

    /// Buffers an orphan whose `justify` verifiably certifies its missing
    /// parent, then wants that parent.
    fn buffer<H: Hasher, V: Verifier>(
        &mut self,
        id: BlockId,
        orphan: Orphan,
        validator: &BlockValidator<H, V>,
        events: &mut TreeEvents,
    ) {
        if self.orphans.len() >= self.limits.max_orphans
            || self.orphans.bytes().saturating_add(orphan.bytes()) > self.limits.max_orphan_bytes
        {
            events.rejected.push((id, Rejection::PoolFull));
            return;
        }
        let justify = match &orphan.item {
            OrphanItem::Proposal(signed) => &signed.proposal().block.header.justify,
            OrphanItem::Block(block) => &block.header.justify,
        };
        let qc = match validator.certs().verify_parent(justify, &orphan.parent) {
            Ok(VerifiedParent::Quorum(qc)) => qc,
            // A root justify means the parent is the epoch's root, which is
            // known.
            Ok(VerifiedParent::Genesis { .. } | VerifiedParent::EpochStart { .. }) => {
                events.rejected.push((
                    id,
                    Rejection::NotAboveRoot {
                        height: orphan.height,
                        root: self.root.height,
                    },
                ));
                return;
            }
            Err(e) => {
                events.rejected.push((id, Rejection::BadJustify(e)));
                return;
            }
        };
        let parent_height = Height::new(orphan.height.get().saturating_sub(1));
        let parent = orphan.parent;
        self.unwant(&id);
        self.orphans.insert(id, orphan);
        self.index_qc(&qc, events);
        if let Some(want) = self.wanted.get_mut(&parent) {
            want.height = Some(parent_height);
        }
    }

    /// Stores a validated block, indexes its `justify`, reports it, and
    /// connects every orphan that was waiting for it.
    fn store<H: Hasher, V: Verifier>(
        &mut self,
        block: ValidatedBlock,
        proposal: Option<ValidatedProposal>,
        unrequested: bool,
        rule: &dyn ProposerRule,
        validator: &BlockValidator<H, V>,
        events: &mut TreeEvents,
    ) {
        let mut queue = vec![(block, proposal, unrequested)];
        while let Some((block, proposal, unrequested)) = queue.pop() {
            let id = block.id();
            if self.blocks.contains_key(&id) {
                continue;
            }
            let parent = block.header().parent_id;
            if let Err(rejection) = self.check_attachable(&parent, block.height()) {
                events.rejected.push((id, rejection));
                continue;
            }
            if let VerifiedParent::Quorum(qc) = block.justify() {
                let qc = qc.clone();
                self.index_qc(&qc, events);
            }
            let parent_height = Height::new(block.height().get().saturating_sub(1));
            let activity = if let Some(stored) = self.blocks.get_mut(&parent) {
                stored.children.insert(id);
                stored.activity.extend(block.justify(), parent_height)
            } else {
                // `check_attachable` passed, so the parent is the root.
                self.root_children.insert(id);
                self.root_meta
                    .activity
                    .extend(block.justify(), parent_height)
            };
            self.unwant(&id);
            self.blocks.insert(
                id,
                Stored {
                    block: block.clone(),
                    activity,
                    children: BTreeSet::new(),
                    unrequested,
                },
            );
            events.inserted.push(id);
            if self
                .qcs
                .get(&block.round())
                .is_some_and(|qc| qc.block_id() == id)
            {
                events.certified.push(id);
            }
            if let Some(valid) = proposal {
                self.proposed.insert(id);
                events.proposals.push(valid);
            }
            let parent_ref = block.as_parent();
            // Pushed in reverse ID order so they pop in ID order.
            for (child_id, orphan) in self.orphans.take_children(&id).into_iter().rev() {
                match orphan.item {
                    OrphanItem::Proposal(signed) => {
                        if let Err(e) = self.check_on_track(&signed, rule) {
                            events
                                .rejected
                                .push((child_id, Rejection::InvalidProposal(e)));
                            continue;
                        }
                        match validator.validate_signed_proposal(*signed, &parent_ref) {
                            Ok(valid) => {
                                let child = valid.block().clone();
                                queue.push((child, Some(valid), true));
                            }
                            Err(e) => events
                                .rejected
                                .push((child_id, Rejection::InvalidProposal(e))),
                        }
                    }
                    OrphanItem::Block(child) => {
                        match validator.validate_block(*child, &parent_ref) {
                            Ok(valid) => queue.push((valid, None, false)),
                            Err(e) => events.rejected.push((child_id, Rejection::InvalidBlock(e))),
                        }
                    }
                }
            }
        }
    }

    /// D-102: a proposal without `TC_{v-1}` must come from the on-track
    /// leader after its parent, which is stored (or the root).
    fn check_on_track(
        &self,
        signed: &SignedProposal,
        rule: &dyn ProposerRule,
    ) -> Result<(), ProposalError> {
        let proposal = signed.proposal();
        if proposal.entry_tc.is_some() {
            return Ok(());
        }
        let header = &proposal.block.header;
        let Some(parent) = self.chain_meta(&header.parent_id) else {
            return Ok(()); // Not attachable; refused by the caller.
        };
        let expected = rule.on_track(header.round, &parent);
        if header.proposer == expected {
            Ok(())
        } else {
            Err(ProposalError::WrongLeader {
                expected,
                found: header.proposer,
            })
        }
    }

    /// T1 bookkeeping for one verified QC.
    fn index_qc(&mut self, qc: &VerifiedQc, events: &mut TreeEvents) {
        let view = qc.view();
        if view > self.high_qc.view() {
            self.high_qc = VerifiedParent::Quorum(qc.clone());
            events.high_qc_raised = true;
        }
        if view <= self.root.round {
            return;
        }
        match self.qcs.get(&view) {
            None => {
                self.qcs.insert(view, qc.clone());
                if self.blocks.contains_key(&qc.block_id()) {
                    events.certified.push(qc.block_id());
                }
            }
            Some(existing) if existing.block_id() == qc.block_id() => {}
            Some(existing) => {
                if events.conflict.is_none() {
                    events.conflict = HaltEvidence::conflicting_qcs(existing, qc);
                }
                return;
            }
        }
        // A certified block at or below the committed round is either stored
        // (committed chain) or conflicting; neither is worth fetching.
        let id = qc.block_id();
        if view > self.committed.round
            && !self.blocks.contains_key(&id)
            && self.orphans.get(&id).is_none()
        {
            self.want(id, Some(view));
        }
    }

    fn want(&mut self, id: BlockId, round: Option<Round>) {
        if self.wanted.contains_key(&id) {
            return;
        }
        let order = self.take_order();
        self.wanted.insert(
            id,
            Want {
                fetch: None,
                order,
                round,
                height: None,
            },
        );
    }

    fn unwant(&mut self, id: &BlockId) {
        self.wanted.remove(id);
    }

    fn take_order(&mut self) -> u64 {
        let order = self.next_order;
        self.next_order = self.next_order.saturating_add(1);
        order
    }

    /// Issues fetches for queued wanted IDs, oldest first, up to the limit.
    fn issue_fetches(&mut self, events: &mut TreeEvents) {
        let room = self
            .limits
            .max_fetches
            .saturating_sub(self.fetches_in_flight());
        let mut queued: Vec<(u64, BlockId)> = self
            .wanted
            .iter()
            .filter(|(_, w)| w.fetch.is_none())
            .map(|(&id, w)| (w.order, id))
            .collect();
        queued.sort_unstable();
        for (_, block_id) in queued.into_iter().take(room) {
            let Some(id) = self.next_fetch else {
                return;
            };
            self.next_fetch = id.checked_next();
            if let Some(want) = self.wanted.get_mut(&block_id) {
                want.fetch = Some(id);
            }
            events.fetches.push(FetchRequest { id, block_id });
        }
    }
}
