//! Serving committed ranges (D-66, D-76, D-83): one pure function over the
//! [`BlockStore`] contract, shared by the simulator and the node runtime.

use std::fmt;

use sagittarius_types::{
    AnchorError, Block, BlockStore, BlockValidator, CertError, CommitProof, Encode, Hasher, Height,
    ParentRef, ProtocolLimits, SyncKind, SyncRequest, SyncResponse, ValidatedBlock, VerifiedParent,
    Verifier,
};

/// The answer to a committed-range request, read from `store`.
///
/// Blocks run from the requested height up to the highest batch tip that has
/// a commit proof and fits, then the tip's child, with the child's QC as
/// `tip_qc` (D-66). At most `min(max, max_sync_blocks)` blocks in all, and
/// the encoded response stays within
/// [`ProtocolLimits::max_sync_response_bytes`] (D-76): if the whole range does
/// not fit, it ends at an earlier batch tip. Empty (no blocks, no QC) when
/// nothing can be proven, or for any request that is not a committed range.
pub fn serve_committed<S: BlockStore>(
    store: &S,
    request: &SyncRequest,
    limits: &ProtocolLimits,
) -> SyncResponse {
    let empty = SyncResponse {
        request_id: request.request_id,
        blocks: Vec::new(),
        tip_qc: None,
        certificates: Vec::new(),
    };
    answer(store, request, limits).unwrap_or(empty)
}

fn answer<S: BlockStore>(
    store: &S,
    request: &SyncRequest,
    limits: &ProtocolLimits,
) -> Option<SyncResponse> {
    let SyncKind::Committed { from_height, max } = request.kind else {
        return None;
    };
    let max = u64::from(max.min(limits.max_sync_blocks));
    let (tip, _) = store.finalized_tip().ok()?;
    let from = from_height.get();
    if max < 2 || from == 0 || from > tip.get() {
        return None;
    }
    // The highest batch tip within `max - 1` blocks (the child is the last).
    let hi = (from + max - 2).min(tip.get());
    let last = (from..=hi)
        .rev()
        .find(|&h| matches!(store.commit_proof(Height::new(h)), Ok(Some(_))))?;
    // One epoch per answer (D-151 B3): the requester validates the blocks
    // under the set of the epoch it is in. An epoch's last batch ends at its
    // boundary.
    let blocks: Vec<Block> = store
        .finalized_range(from_height, Height::new(last))
        .ok()??
        .iter()
        .map(sagittarius_types::ValidatedBlock::to_block)
        .collect();
    let epoch = blocks.first()?.header.epoch;
    let blocks: Vec<Block> = blocks
        .into_iter()
        .take_while(|b| b.header.epoch == epoch)
        .collect();
    // Prefix sizes, then the highest batch tip whose prefix, child, and QC
    // fit under the cap.
    let sizes: Vec<u64> = blocks
        .iter()
        .map(|b| b.to_canonical_bytes().len() as u64)
        .collect();
    let cap = limits.max_sync_response_bytes();
    let mut prefix: u64 = sizes.iter().sum();
    for count in (1..=blocks.len()).rev() {
        let height = Height::new(from + count as u64 - 1);
        if let Ok(Some(proof)) = store.commit_proof(height) {
            let child = proof.child.to_block();
            let qc = proof.child_qc.qc().clone();
            // D-168: at a boundary, the suffix blocks up to the committed
            // one go between the tip and the child.
            let bridge: Vec<Block> = proof
                .bridge
                .iter()
                .map(sagittarius_types::ValidatedBlock::to_block)
                .collect();
            let size = 8
                + 4
                + 1
                + prefix
                + bridge
                    .iter()
                    .map(|b| b.to_canonical_bytes().len() as u64)
                    .sum::<u64>()
                + child.to_canonical_bytes().len() as u64
                + qc.to_canonical_bytes().len() as u64;
            if size <= cap {
                let mut out: Vec<Block> = blocks[..count].to_vec();
                out.extend(bridge);
                out.push(child);
                return Some(SyncResponse {
                    request_id: request.request_id,
                    blocks: out,
                    tip_qc: Some(qc),
                    certificates: Vec::new(),
                });
            }
        }
        prefix -= sizes[count - 1];
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use sagittarius_testkit::TestNetwork;
    use sagittarius_testkit::mocks::MemoryBlockStore;
    use sagittarius_types::{CommitId, RequestId, ValidatedBlock};

    fn request(from: u64, max: u32) -> SyncRequest {
        SyncRequest {
            request_id: RequestId::new(9),
            kind: SyncKind::Committed {
                from_height: Height::new(from),
                max,
            },
        }
    }

    /// Finalizes `chain` in batches ending at the given 1-based heights.
    fn store(net: &TestNetwork, chain: &[ValidatedBlock], tips: &[usize]) -> MemoryBlockStore {
        let mut store = MemoryBlockStore::new(net.genesis().genesis_id());
        for b in chain {
            store.insert_validated(b.clone()).unwrap();
        }
        let mut from = 0;
        for &tip in tips {
            let ids: Vec<_> = chain[from..tip].iter().map(ValidatedBlock::id).collect();
            store
                .finalize(CommitId::new(1), &ids, net.commit_proof(chain, tip - 1))
                .unwrap();
            from = tip;
        }
        store
    }

    #[test]
    fn a_range_ends_at_a_batch_tip_followed_by_its_child() {
        let net = TestNetwork::new(&[1, 1, 1, 1]);
        let chain = net.chain(12);
        let store = store(&net, &chain, &[3, 7, 10]);
        let limits = net.genesis().limits();
        let r = serve_committed(&store, &request(2, 64), limits);
        let heights: Vec<u64> = r.blocks.iter().map(|b| b.header.height.get()).collect();
        assert_eq!(heights, (2..=11).collect::<Vec<_>>());
        assert_eq!(r.tip_qc.unwrap().block_id, chain[10].id());
        assert_eq!(r.request_id, RequestId::new(9));
        // `max` counts the child: with 6, the tip must be within heights
        // 2..=6, so the range is 2 and 3, then 4.
        let r = serve_committed(&store, &request(2, 6), limits);
        assert_eq!(r.blocks.len(), 3);
        assert_eq!(r.blocks[2].header.height, Height::new(4));
        // Nothing provable: past the tip, `max` below 2, no tip in reach,
        // and other request kinds.
        for (from, max) in [(11, 64), (2, 1), (4, 2), (0, 64)] {
            let r = serve_committed(&store, &request(from, max), limits);
            assert!(r.blocks.is_empty() && r.tip_qc.is_none(), "{from} {max}");
        }
        let ancestors = SyncRequest {
            request_id: RequestId::new(1),
            kind: SyncKind::Ancestors {
                block_id: chain[0].id(),
                max: 4,
            },
        };
        assert!(
            serve_committed(&store, &ancestors, limits)
                .blocks
                .is_empty()
        );
    }

    /// D-76: when the whole range does not fit, it ends at an earlier tip.
    #[test]
    fn a_range_shrinks_to_an_earlier_tip_under_the_byte_cap() {
        let net = TestNetwork::new(&[1, 1, 1, 1]);
        let limits = *net.genesis().limits();
        let entry = vec![7u8; usize::try_from(limits.max_tx_bytes).unwrap() - 64];
        let per_block = usize::try_from(limits.max_payload_bytes / limits.max_tx_bytes).unwrap();
        let chain = net.chain_of((0..7).map(|_| vec![entry.clone(); per_block]));
        let store = store(&net, &chain, &[1, 2, 3, 4, 5, 6]);
        let r = serve_committed(&store, &request(1, 64), &limits);
        let size = r.to_canonical_bytes().len() as u64;
        assert!(size <= limits.max_sync_response_bytes(), "{size}");
        assert!(
            r.blocks.len() >= 2 && r.blocks.len() < 7,
            "{}",
            r.blocks.len()
        );
        let last = r.blocks.len() - 1;
        assert_eq!(
            r.tip_qc.unwrap().block_id,
            chain[last].id(),
            "ends with a tip's child and its QC"
        );
    }
}

/// A committed range checked against the finalized tip it extends: the
/// blocks to finalize, up to the epoch's boundary, and their commit proof.
#[derive(Clone, Debug)]
pub struct Committed {
    pub blocks: Vec<ValidatedBlock>,
    pub proof: CommitProof,
}

/// Why a committed range was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommittedError {
    /// No blocks, or no QC for the last one.
    Empty,
    /// The last block's QC does not verify under this epoch's set.
    Qc(CertError),
    Anchor(AnchorError),
    /// The first block is not the finalized tip's child.
    NotExtending,
    /// The last block's justify is not a QC for its parent in the view
    /// before (C1).
    NotProven,
    /// Everything proven is already final.
    NothingNew,
}

impl fmt::Display for CommittedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("an empty range"),
            Self::Qc(e) => write!(f, "the child's QC: {e}"),
            Self::Anchor(e) => write!(f, "the range: {e}"),
            Self::NotExtending => f.write_str("the range does not extend the finalized tip"),
            Self::NotProven => f.write_str("the range is not proven final"),
            Self::NothingNew => f.write_str("nothing new is proven final"),
        }
    }
}

impl std::error::Error for CommittedError {}

/// D-153, D-168: checks a committed-range answer (the format of
/// [`serve_committed`]) against the finalized `tip`, without a block tree,
/// as a follower does. Every block is validated under `validator`, the
/// epoch the tip's child is in, and anchored by the last block's QC (D-80);
/// the last block's justify must certify its parent in the view before
/// (C1). Blocks above the epoch's boundary are the proof's bridge and are
/// not finalized (D-151 B1).
///
/// # Errors
///
/// See [`CommittedError`].
pub fn verify_committed<H: Hasher, V: Verifier>(
    validator: &BlockValidator<H, V>,
    tip: &ParentRef,
    response: &SyncResponse,
) -> Result<Committed, CommittedError> {
    let qc = response.tip_qc.as_ref().ok_or(CommittedError::Empty)?;
    if response.blocks.is_empty() {
        return Err(CommittedError::Empty);
    }
    let first = &response.blocks[0].header;
    if first.parent_id != tip.id || tip.height.checked_next() != Some(first.height) {
        return Err(CommittedError::NotExtending);
    }
    let child_qc = validator
        .certs()
        .verify_qc(qc)
        .map_err(CommittedError::Qc)?;
    let mut blocks = validator
        .validate_anchored(response.blocks.clone(), &child_qc)
        .map_err(CommittedError::Anchor)?;
    let child = blocks.pop().ok_or(CommittedError::Empty)?;
    let VerifiedParent::Quorum(tip_qc) = child.justify().clone() else {
        return Err(CommittedError::NotProven);
    };
    if blocks.is_empty() {
        return Err(CommittedError::NotProven);
    }
    let bridge = match validator.boundary() {
        Some(boundary) => {
            let at = blocks.partition_point(|b| b.height() <= boundary);
            blocks.split_off(at)
        }
        None => Vec::new(),
    };
    let Some(finalized) = blocks.last() else {
        return Err(CommittedError::NothingNew);
    };
    let proof = CommitProof {
        tip_qc,
        child,
        child_qc,
        bridge,
    };
    // C1: the child's justify certifies its parent in the view before.
    if !proof.proves(&finalized.id()) {
        return Err(CommittedError::NotProven);
    }
    Ok(Committed { blocks, proof })
}
