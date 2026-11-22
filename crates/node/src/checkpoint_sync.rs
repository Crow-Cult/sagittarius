//! Certified checkpoint sync (D-130).
//!
//! A peer offers its newest checkpoint that carries a state certificate:
//! the certificate, the executor snapshot, and the finalized blocks from
//! `WINDOW` below the checkpoint to a batch tip, with the tip's child and the
//! child's QC (the committed-range format, D-66). The receiver checks the
//! certificate, the commit proof, that the certified block is in the range,
//! and that the snapshot restores to the certified root, then installs the
//! range as its finalized base.

use std::time::Duration;

use sagittarius_config::{AppExecutor, ValidatedGenesis};
use sagittarius_consensus::{WINDOW, serve_committed};
use sagittarius_crypto::{Blake3Hasher, Ed25519Verifier};
use sagittarius_network::{Inbound, Transport};
use sagittarius_storage::{BlockDb, DataDir};
use sagittarius_types::{
    BlockStore, COMMITMENT_LTHASH, CommitProof, ConsensusMsg, Encode, Executor, ExecutorSnapshot,
    Height, MAX_SNAPSHOT_BYTES, RequestId, SnapshotOffer, SnapshotRequest, SnapshotResponse,
    StateCertificate, SyncKind, SyncRequest, ValidatedBlock, ValidatorId, VerifiedParent,
    VerifiedStateCert, decode_exact_with,
};
use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::runtime::{NodeError, NodeSpec};

type Store = BlockDb<Blake3Hasher, Ed25519Verifier>;

/// The newest stored checkpoint above `above` that has a certificate and a
/// provable range, as an offer (D-130).
pub(crate) fn offer(
    store: &Store,
    genesis: &ValidatedGenesis,
    request: &SnapshotRequest,
) -> SnapshotResponse {
    let none = SnapshotResponse {
        request_id: request.request_id,
        offer: None,
    };
    let Ok(snapshots) = store.snapshots() else {
        return none;
    };
    for (height, snapshot) in snapshots {
        if height <= request.above || snapshot.len() as u64 > MAX_SNAPSHOT_BYTES {
            continue;
        }
        let Some(cert) = store
            .state_cert(height)
            .ok()
            .flatten()
            .and_then(|b| decode_exact_with::<StateCertificate>(&b, &genesis.wire()).ok())
        else {
            continue;
        };
        let from = Height::new(height.get().saturating_sub(WINDOW - 1).max(1));
        let range = serve_committed(
            store,
            &SyncRequest {
                request_id: request.request_id,
                kind: SyncKind::Committed {
                    from_height: from,
                    max: genesis.limits().max_sync_blocks,
                },
            },
            genesis.limits(),
        );
        // The last block is the batch tip's child; the tip must reach the
        // checkpoint.
        let tip = from.get() + range.blocks.len() as u64;
        let (Some(tip_qc), true) = (range.tip_qc, tip >= height.get() + 2) else {
            continue;
        };
        return SnapshotResponse {
            request_id: request.request_id,
            offer: Some(Box::new(SnapshotOffer {
                certificate: cert,
                snapshot,
                blocks: range.blocks,
                tip_qc,
            })),
        };
    }
    none
}

/// A checked offer, ready to install.
pub(crate) struct Checked {
    pub blocks: Vec<ValidatedBlock>,
    pub proof: CommitProof,
    pub snapshot: ExecutorSnapshot,
    pub cert: VerifiedStateCert,
}

/// Checks an offer against `genesis` (D-130).
pub(crate) fn check(genesis: &ValidatedGenesis, offer: &SnapshotOffer) -> Result<Checked, String> {
    let certs = genesis.cert_verifier(&Ed25519Verifier);
    let cert = certs
        .verify_state_cert(&offer.certificate)
        .map_err(|e| format!("certificate: {e}"))?;
    let claim = *cert.claim();
    if claim.commitment != COMMITMENT_LTHASH {
        return Err(format!("unknown commitment {}", claim.commitment));
    }
    let snapshot = ExecutorSnapshot::from_bytes(&offer.snapshot).map_err(|e| e.to_string())?;
    if snapshot.height != claim.height
        || snapshot.block_id != claim.block_id
        || snapshot.state_root != claim.state_root
    {
        return Err("the snapshot is not the certified one".into());
    }
    let child_qc = certs
        .verify_qc(&offer.tip_qc)
        .map_err(|e| format!("tip QC: {e}"))?;
    let validator = genesis.block_validator(&Ed25519Verifier);
    let mut blocks = validator
        .validate_anchored(offer.blocks.clone(), &child_qc)
        .map_err(|e| format!("range: {e}"))?;
    let child = blocks.pop().ok_or("an empty range")?;
    let tip = blocks.last().ok_or("a range without its tip")?;
    let VerifiedParent::Quorum(tip_qc) = child.justify().clone() else {
        return Err("the child does not justify the tip".into());
    };
    let proof = CommitProof {
        tip_qc,
        child,
        child_qc,
        bridge: Vec::new(),
    };
    if !proof.proves(&tip.id()) {
        return Err("the range is not proven final".into());
    }
    let first = blocks[0].height().get();
    // The activity window (D-103) needs the WINDOW blocks up to the
    // checkpoint, or everything from height 1.
    if first > 1 && first + WINDOW > claim.height.get() + 1 {
        return Err("too little history below the checkpoint".into());
    }
    if !blocks
        .iter()
        .any(|b| b.height() == claim.height && b.id() == claim.block_id)
    {
        return Err("the certified block is not in the range".into());
    }
    let mut executor = AppExecutor::new(genesis, Blake3Hasher, Ed25519Verifier);
    executor
        .restore(&snapshot)
        .map_err(|e| format!("snapshot: {e}"))?;
    Ok(Checked {
        blocks,
        proof,
        snapshot,
        cert,
    })
}

/// How long to wait for one offer; the wait for a first connected peer is
/// 8Δ.
const OFFER_WAIT: Duration = Duration::from_secs(10);

/// D-130: before booting, asks each connected peer in turn for a certified
/// checkpoint more than `snapshot_sync_gap` above the local tip, and
/// installs the first that checks. Other messages that arrive meanwhile are
/// dropped; the reducer recovers them by sync once it starts. Returns the
/// checkpoint height synced from.
pub(crate) async fn at_start(
    spec: &NodeSpec,
    genesis: &ValidatedGenesis,
    transport: &Transport,
    inbox: &mut mpsc::Receiver<Inbound>,
    me: ValidatorId,
) -> Result<Option<Height>, NodeError> {
    if spec.snapshot_sync_gap == 0 {
        return Ok(None);
    }
    let verifier = Ed25519Verifier;
    let dir = DataDir::open(&spec.data_dir, genesis.context())?;
    let mut store = BlockDb::open(&dir.blocks_path(), genesis.block_validator(&verifier))?;
    let (tip, _) = store.finalized_tip()?;
    let above = Height::new(tip.get().saturating_add(spec.snapshot_sync_gap));
    let mut peers: Vec<ValidatorId> = genesis
        .validator_set()
        .validators()
        .iter()
        .map(sagittarius_types::Validator::id)
        .filter(|id| *id != me)
        .collect();
    peers.sort();
    let connected = |transport: &Transport| -> Vec<ValidatorId> {
        peers
            .iter()
            .filter(|p| transport.stats(p).is_some_and(|s| s.connected))
            .copied()
            .collect()
    };
    let deadline = Instant::now() + Duration::from_millis(8 * genesis.timing().delta_ms);
    while connected(transport).is_empty() && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    for (n, peer) in (1u64..).zip(connected(transport)) {
        let request = SnapshotRequest {
            request_id: RequestId::new(n),
            above,
        };
        if transport
            .send(&peer, &ConsensusMsg::SnapshotRequest(request))
            .is_err()
        {
            continue;
        }
        let Some(offer) = wait_for(inbox, peer, request.request_id).await else {
            continue;
        };
        match check(genesis, &offer) {
            Ok(checked) => {
                let height = checked.snapshot.height;
                store.install_base(
                    &checked.blocks,
                    &checked.proof,
                    height,
                    &checked.snapshot.to_bytes(),
                    &checked.cert.cert().to_canonical_bytes(),
                )?;
                tracing::info!(
                    from = %peer,
                    height = height.get(),
                    tip = checked.blocks.last().map_or(0, |b| b.height().get()),
                    bytes = checked.snapshot.state.len(),
                    "synced from a certified checkpoint"
                );
                return Ok(Some(height));
            }
            Err(why) => tracing::warn!(from = %peer, reason = why, "checkpoint offer refused"),
        }
    }
    Ok(None)
}

async fn wait_for(
    inbox: &mut mpsc::Receiver<Inbound>,
    peer: ValidatorId,
    id: RequestId,
) -> Option<SnapshotOffer> {
    let deadline = Instant::now() + OFFER_WAIT;
    loop {
        let inbound = tokio::time::timeout_at(deadline, inbox.recv())
            .await
            .ok()??;
        if let ConsensusMsg::SnapshotResponse(r) = inbound.msg
            && inbound.from == peer
            && r.request_id == id
        {
            return r.offer.map(|o| *o);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sagittarius_testkit::TestNetwork;
    use sagittarius_types::{EpochNumber, Executor, StateClaim, StateVote};

    /// A key-value chain of 30 empty blocks with a certified snapshot at 20.
    fn offer_at_20(net: &TestNetwork) -> SnapshotOffer {
        let chain = net.chain(30);
        let mut exec = AppExecutor::new(net.genesis(), Blake3Hasher, Ed25519Verifier);
        for block in &chain[..20] {
            exec.apply_committed(block).unwrap();
        }
        let snapshot = exec.snapshot().unwrap();
        let claim = StateClaim {
            height: snapshot.height,
            block_id: snapshot.block_id,
            commitment: COMMITMENT_LTHASH,
            state_root: snapshot.state_root,
            next_set_hash: None,
        };
        let certs = net.genesis().cert_verifier(&Ed25519Verifier);
        let votes: Vec<_> = (0..3)
            .map(|i| {
                certs
                    .verify_state_vote(&StateVote::sign(
                        net.signer(i),
                        *net.context(),
                        EpochNumber::ZERO,
                        claim,
                        net.id(i),
                    ))
                    .unwrap()
            })
            .collect();
        let cert = certs.assemble_state_cert(&votes).unwrap();
        // Blocks 11 to 24: the batch tip 23 and its child 24.
        SnapshotOffer {
            certificate: cert.cert().clone(),
            snapshot: snapshot.to_bytes(),
            blocks: chain[10..24].iter().map(ValidatedBlock::to_block).collect(),
            tip_qc: net.full_qc(chain[23].round(), chain[23].id()),
        }
    }

    #[test]
    fn a_checkpoint_offer_is_checked_in_every_part() {
        let net = TestNetwork::new(&[1, 1, 1, 1]);
        let good = offer_at_20(&net);
        let checked = check(net.genesis(), &good).unwrap();
        assert_eq!(checked.blocks.len(), 13);
        assert_eq!(checked.snapshot.height, Height::new(20));

        let mut root = good.clone();
        let mut snapshot = ExecutorSnapshot::from_bytes(&root.snapshot).unwrap();
        snapshot.state.push(0);
        root.snapshot = snapshot.to_bytes();
        assert!(
            check(net.genesis(), &root).is_err(),
            "a snapshot that does not restore"
        );

        let mut cert = good.clone();
        cert.certificate.claim.state_root = sagittarius_types::Digest::new([1; 32]);
        assert!(check(net.genesis(), &cert).is_err(), "a forged claim");

        let mut short = good.clone();
        short.blocks.drain(..10);
        assert!(
            check(net.genesis(), &short).is_err(),
            "the certified block is missing"
        );

        let mut unproven = good.clone();
        unproven.blocks.pop();
        assert!(
            check(net.genesis(), &unproven).is_err(),
            "no child for the tip QC"
        );

        let mut thin = good;
        thin.blocks.drain(..5);
        assert!(
            check(net.genesis(), &thin).is_err(),
            "less than a window of history"
        );
    }
}
