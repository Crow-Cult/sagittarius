//! Blocks waiting for a missing parent.

use std::collections::{BTreeMap, BTreeSet};

use sagittarius_types::{Block, BlockId, Encode, Height, Round, SignedProposal};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum OrphanItem {
    /// A proposal whose leader signature was checked (the type proves it);
    /// fully validated once the parent arrives.
    Proposal(Box<SignedProposal>),
    /// A block returned for a fetch of its ID.
    Block(Box<Block>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Orphan {
    pub(crate) item: OrphanItem,
    pub(crate) parent: BlockId,
    pub(crate) height: Height,
    pub(crate) round: Round,
    bytes: usize,
}

impl Orphan {
    pub(crate) fn proposal(signed: SignedProposal) -> Self {
        let header = &signed.proposal().block.header;
        let (parent, height, round) = (header.parent_id, header.height, header.round);
        let bytes = signed.proposal().to_canonical_bytes().len();
        Self {
            item: OrphanItem::Proposal(Box::new(signed)),
            parent,
            height,
            round,
            bytes,
        }
    }

    pub(crate) fn block(block: Block) -> Self {
        let header = &block.header;
        let (parent, height, round) = (header.parent_id, header.height, header.round);
        let bytes = block.to_canonical_bytes().len();
        Self {
            item: OrphanItem::Block(Box::new(block)),
            parent,
            height,
            round,
            bytes,
        }
    }

    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }
}

/// Orphans keyed by ID and by missing parent. Iteration is in ID order, so
/// draining is deterministic.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct OrphanPool {
    by_id: BTreeMap<BlockId, Orphan>,
    by_parent: BTreeMap<BlockId, BTreeSet<BlockId>>,
    bytes: usize,
}

impl OrphanPool {
    pub(crate) fn len(&self) -> usize {
        self.by_id.len()
    }

    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }

    pub(crate) fn get(&self, id: &BlockId) -> Option<&Orphan> {
        self.by_id.get(id)
    }

    pub(crate) fn in_round(&self, round: Round) -> usize {
        self.by_id.values().filter(|o| o.round == round).count()
    }

    pub(crate) fn insert(&mut self, id: BlockId, orphan: Orphan) {
        self.by_parent.entry(orphan.parent).or_default().insert(id);
        self.bytes += orphan.bytes;
        if let Some(old) = self.by_id.insert(id, orphan) {
            self.bytes -= old.bytes;
        }
    }

    /// Replaces a fetched block with the signed proposal for the same block,
    /// so the proposal is reported once the parent arrives.
    pub(crate) fn upgrade(&mut self, id: &BlockId, signed: SignedProposal) {
        if let Some(orphan) = self.by_id.get_mut(id)
            && matches!(orphan.item, OrphanItem::Block(_))
        {
            orphan.item = OrphanItem::Proposal(Box::new(signed));
        }
    }

    /// Removes and returns the orphans waiting for `parent`, in ID order.
    pub(crate) fn take_children(&mut self, parent: &BlockId) -> Vec<(BlockId, Orphan)> {
        let ids = self.by_parent.remove(parent).unwrap_or_default();
        ids.into_iter()
            .filter_map(|id| {
                let orphan = self.by_id.remove(&id)?;
                self.bytes -= orphan.bytes;
                Some((id, orphan))
            })
            .collect()
    }

    /// Keeps only orphans for which `keep` holds.
    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&Orphan) -> bool) -> usize {
        let before = self.by_id.len();
        let dropped: Vec<BlockId> = self
            .by_id
            .iter()
            .filter(|(_, o)| !keep(o))
            .map(|(&id, _)| id)
            .collect();
        for id in dropped {
            if let Some(orphan) = self.by_id.remove(&id) {
                self.bytes -= orphan.bytes;
                if let Some(siblings) = self.by_parent.get_mut(&orphan.parent) {
                    siblings.remove(&id);
                    if siblings.is_empty() {
                        self.by_parent.remove(&orphan.parent);
                    }
                }
            }
        }
        before - self.by_id.len()
    }
}
