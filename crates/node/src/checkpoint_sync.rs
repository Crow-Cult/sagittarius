//! Certified checkpoint sync (D-130).
//!
//! A peer offers its newest checkpoint that carries a state certificate:
//! the certificate, the executor snapshot, and the finalized blocks from
//! `WINDOW` below the checkpoint to a batch tip, with the tip's child and the
//! child's QC (the committed-range format, D-66). The receiver checks the
//! certificate, the commit proof, that the certified block is in the range,
//! and that the snapshot restores to the certified root, then installs the
//! range as its finalized base.
//!
//! On a version 2 chain the offer also carries one link per epoch from the
//! asker's to the checkpoint's: the boundary certificate and the next set
//! (D-152, D-171). The asker checks them in order from the set it holds,
//! so it verifies the checkpoint under its own epoch's set, and records
//! them; a checkpoint at a boundary leaves it at the start of the next
//! epoch, rooted at the closing block.
//!
//! On a version 3 chain the offer also carries the commitment 2 certificate
//! at the checkpoint's height (D-203); the asker checks that the restored
//! state tree has the certified root, and stores both certificates. A
//! checkpoint without both is not offered.

use std::time::Duration;

use sagittarius_config::{AppExecutor, ValidatedGenesis};
use sagittarius_consensus::{WINDOW, serve_committed, verify_committed};
use sagittarius_crypto::{Blake3Hasher, Ed25519Verifier};
use sagittarius_network::{Inbound, Transport};
use sagittarius_storage::{BlockDb, DataDir};
use sagittarius_types::{
    BlockId, BlockStore, COMMITMENT_LTHASH, COMMITMENT_TREE, CommitProof, ConsensusMsg, Encode,
    EpochLink, EpochNumber, Executor, ExecutorSnapshot, HashedIds, Height, MAX_EPOCH_LINKS,
    MAX_SNAPSHOT_BYTES, ParentRef, RequestId, Round, SnapshotOffer, SnapshotRequest,
    SnapshotResponse, StateCertificate, SyncKind, SyncRequest, SyncResponse, ValidatedBlock,
    ValidatorEntry, ValidatorId, ValidatorSet, VerifiedStateCert, decode_exact_with, entries_hash,
};
use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::runtime::{NodeError, NodeSpec};

type Store = BlockDb<Blake3Hasher, Ed25519Verifier>;
type Validator = sagittarius_types::BlockValidator<Blake3Hasher, Ed25519Verifier>;

/// Why a stored checkpoint is not offered to an asker.
enum Unlinked {
    /// This store lacks a link on the way.
    Missing,
    /// More links than one offer may carry (D-171).
    TooFar,
}

/// D-171: the links from `from` up to the checkpoint certified by `cert`
/// (through its own epoch when it is at that epoch's boundary), at most
/// `max` of them.
fn links(
    store: &Store,
    genesis: &ValidatedGenesis,
    from: EpochNumber,
    cert: &StateCertificate,
    max: usize,
) -> Result<Vec<EpochLink>, Unlinked> {
    let at_boundary =
        store.validator_of(cert.epoch).and_then(Validator::boundary) == Some(cert.claim.height);
    let end = cert.epoch.get() + u64::from(at_boundary);
    let needed = end.saturating_sub(from.get());
    if usize::try_from(needed).map_or(true, |n| n > max) {
        return Err(Unlinked::TooFar);
    }
    (from.get()..end)
        .map(|e| {
            let (bytes, validators) = store.epoch_link(EpochNumber::new(e)).ok()??;
            let certificate =
                decode_exact_with::<StateCertificate>(&bytes, &genesis.wire()).ok()?;
            Some(EpochLink {
                certificate,
                validators,
            })
        })
        .collect::<Option<Vec<_>>>()
        .ok_or(Unlinked::Missing)
}

/// The newest stored checkpoint above `above` that has a certificate and a
/// provable range, as an offer (D-130); on version 2, one the asker's epoch
/// reaches within [`MAX_EPOCH_LINKS`] links (D-171).
pub(crate) fn offer(
    store: &Store,
    genesis: &ValidatedGenesis,
    request: &SnapshotRequest,
) -> SnapshotResponse {
    offer_within(store, genesis, request, MAX_EPOCH_LINKS)
}

/// [`offer`] with at most `max_links` epoch links. A checkpoint further
/// from the asker's epoch is skipped, not offered: the asker could not
/// decode it, and an older checkpoint may still be within reach. An asker
/// beyond every stored one gets no offer at once and syncs by range.
fn offer_within(
    store: &Store,
    genesis: &ValidatedGenesis,
    request: &SnapshotRequest,
    max_links: usize,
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
        // D-203: on version 3 the tree's certificate goes with it.
        let tree_certificate = if genesis.context().is_v3() {
            let Some(tree) = store
                .tree_cert(height)
                .ok()
                .flatten()
                .and_then(|b| decode_exact_with::<StateCertificate>(&b, &genesis.wire()).ok())
            else {
                continue;
            };
            Some(tree)
        } else {
            None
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
        let epochs = match request.epoch {
            Some(from) => match links(store, genesis, from, &cert, max_links) {
                Ok(links) => Some(links),
                Err(Unlinked::TooFar) => {
                    tracing::debug!(
                        asker = from.get(),
                        checkpoint = cert.epoch.get(),
                        "checkpoint more than {max_links} epochs ahead of the asker: not offered"
                    );
                    continue;
                }
                Err(Unlinked::Missing) => continue,
            },
            None => None,
        };
        return SnapshotResponse {
            request_id: request.request_id,
            offer: Some(Box::new(SnapshotOffer {
                certificate: cert,
                snapshot,
                blocks: range.blocks,
                tip_qc,
                epochs,
                tree_certificate,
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
    /// On version 3, the commitment 2 certificate at the same height
    /// (D-203).
    pub tree_cert: Option<VerifiedStateCert>,
    /// The epochs to record first (D-171): the epoch that closed, its
    /// closing block, the next set, and the boundary certificate.
    pub epochs: Vec<(EpochNumber, BlockId, Vec<ValidatorEntry>, Vec<u8>)>,
}

/// Checks an offer against the epoch `held` the asker is in, with its
/// validator `validator` (D-130, D-171).
pub(crate) fn check(
    genesis: &ValidatedGenesis,
    validator: &Validator,
    offer: &SnapshotOffer,
) -> Result<Checked, String> {
    // D-171: from the held epoch, each link proves the next set.
    let mut chain = vec![validator.clone()];
    let mut epochs = Vec::new();
    for link in offer.epochs.iter().flatten() {
        let current = chain.last().ok_or("no epoch")?;
        let epoch = current.certs().set().epoch();
        let cert = current
            .certs()
            .verify_state_cert(&link.certificate)
            .map_err(|e| format!("epoch {epoch} link: {e}"))?;
        let claim = cert.claim();
        let next = EpochNumber::new(epoch.get() + 1);
        if current.boundary() != Some(claim.height)
            || claim.next_set_hash != Some(entries_hash(&Blake3Hasher, next, &link.validators))
        {
            return Err(format!("epoch {epoch} link does not prove the next set"));
        }
        let set = ValidatorSet::try_new(next, link.validators.clone(), &HashedIds(&Blake3Hasher))
            .map_err(|e| format!("epoch {next} set: {e}"))?;
        chain.push(current.for_epoch(&set, claim.block_id));
        epochs.push((
            epoch,
            claim.block_id,
            link.validators.clone(),
            link.certificate.to_canonical_bytes(),
        ));
    }
    // The checkpoint is certified by its epoch's set: the last one proven,
    // or the one before when the checkpoint is that epoch's boundary.
    let validator = chain
        .iter()
        .rev()
        .find(|v| v.certs().set().epoch() == offer.certificate.epoch)
        .ok_or("the checkpoint's epoch is not proven")?;
    let last = chain.last().ok_or("no epoch")?;
    if validator.certs().set().epoch() != last.certs().set().epoch()
        && validator.boundary() != Some(offer.certificate.claim.height)
    {
        return Err("the checkpoint is not in the last epoch proven".into());
    }
    let cert = validator
        .certs()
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
    let first = offer.blocks.first().ok_or("an empty range")?;
    let below = ParentRef {
        id: first.header.parent_id,
        height: Height::new(first.header.height.get().saturating_sub(1)),
        round: Round::ZERO,
        timestamp: sagittarius_types::Millis::ZERO,
    };
    let response = SyncResponse {
        request_id: RequestId::new(0),
        blocks: offer.blocks.clone(),
        tip_qc: Some(offer.tip_qc.clone()),
        certificates: Vec::new(),
    };
    let committed = verify_committed(validator, &below, &response).map_err(|e| e.to_string())?;
    let blocks = committed.blocks;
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
    let tree_cert = check_tree(genesis, validator, offer, &claim, &executor)?;
    Ok(Checked {
        blocks,
        proof: committed.proof,
        snapshot,
        cert,
        tree_cert,
        epochs,
    })
}

/// D-203: on version 3 the offer's commitment 2 certificate is for the
/// checkpoint's height and block, under the same epoch's set, and the tree
/// `executor` restored has its root; before version 3 there is none.
fn check_tree(
    genesis: &ValidatedGenesis,
    validator: &Validator,
    offer: &SnapshotOffer,
    claim: &sagittarius_types::StateClaim,
    executor: &AppExecutor<Blake3Hasher, Ed25519Verifier>,
) -> Result<Option<VerifiedStateCert>, String> {
    match (&offer.tree_certificate, genesis.context().is_v3()) {
        (None, false) => Ok(None),
        (Some(tree), true) => {
            let tree = validator
                .certs()
                .verify_state_cert(tree)
                .map_err(|e| format!("tree certificate: {e}"))?;
            let at = tree.claim();
            if at.commitment != COMMITMENT_TREE
                || at.height != claim.height
                || at.block_id != claim.block_id
            {
                return Err("the tree certificate is not for the checkpoint".into());
            }
            let restored = executor.exchange().map(|e| e.tree().root());
            if restored != Some(at.state_root) {
                return Err("the restored tree is not the certified one".into());
            }
            Ok(Some(tree))
        }
        _ => Err("the tree certificate's presence does not match the version".into()),
    }
}

/// How long to wait for one offer; the wait for a first connected peer is
/// 8Δ and a second.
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
    let held = genesis.context().is_v2().then(|| store.epoch());
    let connected = |transport: &Transport| -> Vec<ValidatorId> {
        transport
            .connected()
            .into_iter()
            .filter(|p| *p != me)
            .collect()
    };
    // A higher-ID node waits up to a second before dialing a lower one
    // (D-170), and validators never dial a node they have no address for.
    let deadline = Instant::now()
        + Duration::from_millis(8 * genesis.timing().delta_ms)
        + Duration::from_secs(1);
    while connected(transport).is_empty() && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    for (n, peer) in (1u64..).zip(connected(transport)) {
        let request = SnapshotRequest {
            request_id: RequestId::new(n),
            above,
            epoch: held,
        };
        if transport
            .send(&peer, &ConsensusMsg::SnapshotRequest(request))
            .is_err()
        {
            continue;
        }
        let Some(offer) =
            wait_for(inbox, transport, &store, genesis, peer, request.request_id).await
        else {
            continue;
        };
        match check(genesis, &store.validator().clone(), &offer) {
            Ok(checked) => {
                let height = checked.snapshot.height;
                store.install_base(
                    &checked.epochs,
                    &checked.blocks,
                    &checked.proof,
                    height,
                    &checked.snapshot.to_bytes(),
                    &checked.cert.cert().to_canonical_bytes(),
                    checked
                        .tree_cert
                        .as_ref()
                        .map(|t| t.cert().to_canonical_bytes())
                        .as_deref(),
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
    // No offer: nothing far enough ahead, or (D-171) every stored
    // checkpoint more than MAX_EPOCH_LINKS epochs ahead; peers skip those
    // at once, so this is reached without waiting out each peer.
    tracing::info!(
        above = above.get(),
        "no certified checkpoint offered within reach; syncing by range"
    );
    Ok(None)
}

/// The offer `peer` sends for request `id`, waiting at most
/// [`OFFER_WAIT`]. Requests from peers starting up at the same time are
/// answered from `store` meanwhile, so two starting nodes never wait on each
/// other; other messages are dropped.
async fn wait_for(
    inbox: &mut mpsc::Receiver<Inbound>,
    transport: &Transport,
    store: &Store,
    genesis: &ValidatedGenesis,
    peer: ValidatorId,
    id: RequestId,
) -> Option<SnapshotOffer> {
    let deadline = Instant::now() + OFFER_WAIT;
    loop {
        let inbound = tokio::time::timeout_at(deadline, inbox.recv())
            .await
            .ok()??;
        match inbound.msg {
            ConsensusMsg::SnapshotResponse(r) if inbound.from == peer && r.request_id == id => {
                return r.offer.map(|o| *o);
            }
            ConsensusMsg::SnapshotRequest(request) => {
                let response = offer(store, genesis, &request);
                let _ = transport.send(&inbound.from, &ConsensusMsg::SnapshotResponse(response));
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sagittarius_testkit::TestNetwork;
    use sagittarius_types::{EpochNumber, Executor, Round, StateClaim, StateVote};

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
            epochs: None,
            tree_certificate: None,
        }
    }

    #[test]
    fn a_checkpoint_offer_is_checked_in_every_part() {
        let net = TestNetwork::new(&[1, 1, 1, 1]);
        let good = offer_at_20(&net);
        let checked = check(net.genesis(), &net.block_validator(), &good).unwrap();
        assert_eq!(checked.blocks.len(), 13);
        assert_eq!(checked.snapshot.height, Height::new(20));

        let mut root = good.clone();
        let mut snapshot = ExecutorSnapshot::from_bytes(&root.snapshot).unwrap();
        snapshot.state.push(0);
        root.snapshot = snapshot.to_bytes();
        assert!(
            check(net.genesis(), &net.block_validator(), &root).is_err(),
            "a snapshot that does not restore"
        );

        let mut cert = good.clone();
        cert.certificate.claim.state_root = sagittarius_types::Digest::new([1; 32]);
        assert!(
            check(net.genesis(), &net.block_validator(), &cert).is_err(),
            "a forged claim"
        );

        let mut short = good.clone();
        short.blocks.drain(..10);
        assert!(
            check(net.genesis(), &net.block_validator(), &short).is_err(),
            "the certified block is missing"
        );

        let mut unproven = good.clone();
        unproven.blocks.pop();
        assert!(
            check(net.genesis(), &net.block_validator(), &unproven).is_err(),
            "no child for the tip QC"
        );

        let mut thin = good;
        thin.blocks.drain(..5);
        assert!(
            check(net.genesis(), &net.block_validator(), &thin).is_err(),
            "less than a window of history"
        );
    }

    /// D-203: a version 3 checkpoint at 20 carries the commitment 2
    /// certificate; the asker refuses it missing, for another height or
    /// block or commitment, or for a root the restored tree does not have.
    #[test]
    #[allow(clippy::too_many_lines)]
    fn a_version_3_checkpoint_carries_the_tree_certificate() {
        let net = TestNetwork::with_version(
            &[1, 1, 1, 1],
            sagittarius_types::Timing::DEFAULT,
            sagittarius_types::ProtocolLimits::DEFAULT,
            sagittarius_config::Application::Exchange(
                sagittarius_orderbook::ExchangeGenesis::devnet([], 0, None),
            ),
            Some(sagittarius_types::PROTOCOL_V3),
        );
        let chain = net.epoch_chain(30);
        let mut exec = AppExecutor::new(net.genesis(), Blake3Hasher, Ed25519Verifier);
        for block in &chain[..20] {
            exec.apply_committed(block).unwrap();
        }
        let snapshot = exec.snapshot().unwrap();
        let validator = net.block_validator();
        let lthash = StateClaim {
            height: snapshot.height,
            block_id: snapshot.block_id,
            commitment: COMMITMENT_LTHASH,
            state_root: snapshot.state_root,
            next_set_hash: None,
        };
        let tree = StateClaim {
            commitment: COMMITMENT_TREE,
            state_root: exec.exchange().unwrap().tree().root(),
            ..lthash
        };
        let good = SnapshotOffer {
            certificate: certify(&net, &validator, lthash),
            snapshot: snapshot.to_bytes(),
            blocks: chain[10..24].iter().map(ValidatedBlock::to_block).collect(),
            tip_qc: net.qc_in(EpochNumber::ZERO, chain[23].round(), chain[23].id(), 0..4),
            epochs: Some(Vec::new()),
            tree_certificate: Some(certify(&net, &validator, tree)),
        };
        let checked = check(net.genesis(), &validator, &good).unwrap();
        assert_eq!(checked.tree_cert.unwrap().claim(), &tree);
        // The offer's encoding carries it on version 3.
        let response = SnapshotResponse {
            request_id: RequestId::new(1),
            offer: Some(Box::new(good.clone())),
        };
        let decoded: SnapshotResponse =
            decode_exact_with(&response.to_canonical_bytes(), &net.wire()).unwrap();
        assert_eq!(decoded, response);

        let refused = |offer: &SnapshotOffer| {
            check(net.genesis(), &validator, offer)
                .err()
                .expect("refused")
        };
        let missing = SnapshotOffer {
            tree_certificate: None,
            ..good.clone()
        };
        assert!(refused(&missing).contains("presence"));
        let forged = SnapshotOffer {
            tree_certificate: Some(certify(
                &net,
                &validator,
                StateClaim {
                    state_root: sagittarius_types::Digest::new([1; 32]),
                    ..tree
                },
            )),
            ..good.clone()
        };
        assert!(
            refused(&forged).contains("restored tree"),
            "{}",
            refused(&forged)
        );
        for other in [
            StateClaim {
                height: Height::new(10),
                ..tree
            },
            StateClaim {
                block_id: chain[18].id(),
                ..tree
            },
            lthash,
        ] {
            let offer = SnapshotOffer {
                tree_certificate: Some(certify(&net, &validator, other)),
                ..good.clone()
            };
            assert!(
                refused(&offer).contains("not for the checkpoint"),
                "{other:?}"
            );
        }
        // Signed by too few: not a certificate.
        let mut thin = good.clone();
        if let Some(t) = thin.tree_certificate.as_mut() {
            t.claim.state_root = sagittarius_types::Digest::new([2; 32]);
        }
        assert!(
            refused(&thin).contains("tree certificate:"),
            "{}",
            refused(&thin)
        );
        // A version 2 asker refuses an offer that carries one.
        let v2 = TestNetwork::v2(&[1, 1, 1, 1]);
        let (v2_offer, _) = offer_at_1500(&v2);
        let with_tree = SnapshotOffer {
            tree_certificate: Some(v2_offer.certificate.clone()),
            ..v2_offer
        };
        assert!(
            check(v2.genesis(), &v2.block_validator(), &with_tree)
                .err()
                .is_some_and(|e| e.contains("presence"))
        );
    }

    /// A certificate over `claim` by every validator of `validator`'s
    /// epoch.
    fn certify(net: &TestNetwork, validator: &Validator, claim: StateClaim) -> StateCertificate {
        let certs = validator.certs();
        let epoch = certs.set().epoch();
        let votes: Vec<_> = (0..net.len())
            .map(|i| {
                certs
                    .verify_state_vote(&StateVote::sign(
                        net.signer(i),
                        *net.context(),
                        epoch,
                        claim,
                        net.id(i),
                    ))
                    .unwrap()
            })
            .collect();
        certs.assemble_state_cert(&votes).unwrap().cert().clone()
    }

    /// D-171: a version 2 checkpoint at 1,500 (epoch 1), proven from epoch
    /// 0 by the boundary certificate at 1,000 and the next set.
    fn offer_at_1500(net: &TestNetwork) -> (SnapshotOffer, Vec<ValidatedBlock>) {
        let chain = net.epoch_chain(1_503);
        let mut exec = AppExecutor::new(net.genesis(), Blake3Hasher, Ed25519Verifier);
        let mut boundary = None;
        for block in &chain[..1_500] {
            let result = exec.apply_committed(block).unwrap();
            if block.height() == Height::new(1_000) {
                boundary = Some(StateClaim {
                    height: block.height(),
                    block_id: block.id(),
                    commitment: COMMITMENT_LTHASH,
                    state_root: result.state_root,
                    next_set_hash: exec.boundary_set_hash(block.height()),
                });
            }
        }
        let link = certify(net, &net.block_validator(), boundary.unwrap());
        let snapshot = exec.snapshot().unwrap();
        let e1 = net.validator_in(EpochNumber::new(1), chain[999].id());
        let cert = certify(
            net,
            &e1,
            StateClaim {
                height: snapshot.height,
                block_id: snapshot.block_id,
                commitment: COMMITMENT_LTHASH,
                state_root: snapshot.state_root,
                next_set_hash: None,
            },
        );
        let offer = SnapshotOffer {
            certificate: cert,
            snapshot: snapshot.to_bytes(),
            blocks: chain[1_490..1_502]
                .iter()
                .map(ValidatedBlock::to_block)
                .collect(),
            tip_qc: net.qc_in(
                EpochNumber::new(1),
                chain[1_501].round(),
                chain[1_501].id(),
                0..net.len(),
            ),
            epochs: Some(vec![EpochLink {
                certificate: link,
                validators: net.entries(),
            }]),
            tree_certificate: None,
        };
        (offer, chain)
    }

    #[test]
    fn an_offer_in_a_later_epoch_is_proven_link_by_link() {
        let net = TestNetwork::v2(&[1, 1, 1, 1]);
        let (good, chain) = offer_at_1500(&net);
        let held = net.block_validator();
        let checked = check(net.genesis(), &held, &good).unwrap();
        assert_eq!(checked.epochs.len(), 1);
        assert_eq!(checked.epochs[0].0, EpochNumber::ZERO);
        assert_eq!(checked.epochs[0].1, chain[999].id());
        assert_eq!(checked.blocks.last().unwrap().height(), Height::new(1_501));

        let mut unproven = good.clone();
        unproven.epochs = Some(Vec::new());
        assert!(
            check(net.genesis(), &held, &unproven).is_err(),
            "epoch 1's set is not proven"
        );
        let mut other_set = good.clone();
        if let Some(links) = other_set.epochs.as_mut() {
            links[0].validators[0].voting_power = sagittarius_types::VotingPower::new(5);
        }
        assert!(
            check(net.genesis(), &held, &other_set).is_err(),
            "a set the certificate does not name"
        );
        let mut twice = good.clone();
        if let Some(links) = twice.epochs.as_mut() {
            links.push(links[0].clone());
        }
        assert!(
            check(net.genesis(), &held, &twice).is_err(),
            "epoch 0's certificate does not prove epoch 1's end"
        );
        // A certificate of epoch 0's set at another boundary height (2,000)
        // naming a set proves nothing: links are at their epoch's boundary.
        let mut elsewhere = good.clone();
        if let Some(links) = elsewhere.epochs.as_mut() {
            let mut claim = links[0].certificate.claim;
            claim.height = Height::new(2_000);
            links[0].certificate = certify(&net, &held, claim);
        }
        assert!(
            check(net.genesis(), &held, &elsewhere).is_err(),
            "a link away from its epoch's boundary"
        );
        // An asker already in epoch 1 needs no link, and refuses epoch 0's.
        let e1 = net.validator_in(EpochNumber::new(1), chain[999].id());
        let mut bare = good.clone();
        bare.epochs = Some(Vec::new());
        assert!(check(net.genesis(), &e1, &bare).is_ok());
        assert!(check(net.genesis(), &e1, &good).is_err());
    }

    /// D-171: an offer carries at most the cap's links. A checkpoint further
    /// from the asker's epoch is not offered at all (the asker could not
    /// decode it), so the asker gets no offer at once and syncs by range.
    #[test]
    fn a_checkpoint_beyond_the_link_cap_is_not_offered() {
        let net = TestNetwork::v2(&[1, 1, 1, 1]);
        let (good, _) = offer_at_1500(&net);
        let checked = check(net.genesis(), &net.block_validator(), &good).unwrap();
        let dir = std::env::temp_dir().join(format!("sagittarius-link-cap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut store = Store::open(&dir.join("blocks.redb"), net.block_validator()).unwrap();
        store
            .install_base(
                &checked.epochs,
                &checked.blocks,
                &checked.proof,
                checked.snapshot.height,
                &checked.snapshot.to_bytes(),
                &checked.cert.cert().to_canonical_bytes(),
                None,
            )
            .unwrap();
        let from_epoch_0 = SnapshotRequest {
            request_id: RequestId::new(1),
            above: Height::new(1),
            epoch: Some(EpochNumber::ZERO),
        };
        // One link from epoch 0 to the checkpoint in epoch 1.
        let within = offer_within(&store, net.genesis(), &from_epoch_0, 1);
        let offered = within.offer.expect("one link is within a cap of one");
        assert_eq!(offered.epochs.map(|l| l.len()), Some(1));
        assert_eq!(offered.certificate, good.certificate);
        assert!(
            offer_within(&store, net.genesis(), &from_epoch_0, 0)
                .offer
                .is_none(),
            "beyond the cap, no offer"
        );
        // An asker already in epoch 1 needs no link, so even a cap of zero
        // reaches it.
        let from_epoch_1 = SnapshotRequest {
            epoch: Some(EpochNumber::new(1)),
            ..from_epoch_0
        };
        let current = offer_within(&store, net.genesis(), &from_epoch_1, 0);
        assert_eq!(
            current.offer.and_then(|o| o.epochs).map(|l| l.len()),
            Some(0)
        );
        // The node's own cap is D-171's.
        assert!(offer(&store, net.genesis(), &from_epoch_0).offer.is_some());
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A checkpoint at a boundary: its range ends at the closing block,
    /// bridged by an empty suffix block; installed, the store begins the
    /// next epoch on it.
    #[test]
    fn a_checkpoint_at_a_boundary_installs_into_the_next_epoch() {
        let net = TestNetwork::v2(&[1, 1, 1, 1]);
        let chain = net.epoch_chain(1_000);
        let validator = net.block_validator();
        let mut parent = chain[999].as_parent();
        let mut suffix = Vec::new();
        for _ in 0..2 {
            let justify = sagittarius_types::ParentCertificate::Quorum(net.qc_in(
                EpochNumber::ZERO,
                parent.round,
                parent.id,
                0..net.len(),
            ));
            let mut block = net.block(
                &parent,
                justify,
                Round::new(parent.round.get() + 1),
                sagittarius_types::Payload::new(Vec::new()),
            );
            block.header.epoch = EpochNumber::ZERO;
            let block = validator.validate_block(block, &parent).unwrap();
            parent = block.as_parent();
            suffix.push(block);
        }
        let mut exec = AppExecutor::new(net.genesis(), Blake3Hasher, Ed25519Verifier);
        for block in &chain {
            exec.apply_committed(block).unwrap();
        }
        let snapshot = exec.snapshot().unwrap();
        let claim = StateClaim {
            height: snapshot.height,
            block_id: snapshot.block_id,
            commitment: COMMITMENT_LTHASH,
            state_root: snapshot.state_root,
            next_set_hash: exec.boundary_set_hash(snapshot.height),
        };
        let cert = certify(&net, &validator, claim);
        let blocks: Vec<_> = chain[990..]
            .iter()
            .chain(&suffix)
            .map(ValidatedBlock::to_block)
            .collect();
        let offer = SnapshotOffer {
            certificate: cert.clone(),
            snapshot: snapshot.to_bytes(),
            blocks,
            tip_qc: net.qc_in(EpochNumber::ZERO, suffix[1].round(), suffix[1].id(), 0..4),
            epochs: Some(vec![EpochLink {
                certificate: cert,
                validators: net.entries(),
            }]),
            tree_certificate: None,
        };
        let checked = check(net.genesis(), &validator, &offer).unwrap();
        assert_eq!(checked.blocks.last().unwrap().id(), chain[999].id());
        assert_eq!(checked.proof.bridge, vec![suffix[0].clone()]);
        let dir = std::env::temp_dir().join(format!(
            "sagittarius-boundary-install-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut store = Store::open(&dir.join("blocks.redb"), validator.clone()).unwrap();
        store
            .install_base(
                &checked.epochs,
                &checked.blocks,
                &checked.proof,
                checked.snapshot.height,
                &checked.snapshot.to_bytes(),
                &checked.cert.cert().to_canonical_bytes(),
                None,
            )
            .unwrap();
        assert_eq!(store.epoch(), EpochNumber::new(1));
        assert_eq!(store.validator().certs().root(), chain[999].id());
        assert!(store.epoch_link(EpochNumber::ZERO).unwrap().is_some());
        drop(store);
        let store = Store::open(&dir.join("blocks.redb"), validator).unwrap();
        assert_eq!(store.epoch(), EpochNumber::new(1));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
