//! D-78 and D-80: the `redb` block store keeps the `BlockStore` contract
//! across reopening, power cuts, and corruption, and reads blocks back only
//! by anchored validation.

mod common;

use common::TempDir;
use sagittarius_storage::fault::{FaultyBackend, Rng};
use sagittarius_storage::{BlockDb, DataDir, DbError, DirError};
use sagittarius_testkit::TestNetwork;
use sagittarius_types::{
    BlockStore, CommitId, Height, ParentCertificate, Payload, Round, ValidatedBlock,
};

fn ids(blocks: &[ValidatedBlock]) -> Vec<sagittarius_types::BlockId> {
    blocks.iter().map(ValidatedBlock::id).collect()
}

/// The contract test of the in-memory mock, run against the durable store
/// with a reopen after each step that must persist.
#[test]
#[allow(clippy::too_many_lines)] // one scenario across four reopenings
fn the_store_keeps_the_block_store_contract_across_reopening() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let tmp = TempDir::new("store");
    let dir = DataDir::open(tmp.path(), net.context()).unwrap();
    let open = || BlockDb::open(&dir.blocks_path(), net.block_validator()).unwrap();
    let chain = net.chain(4);
    let mut store = open();
    assert_eq!(
        store.insert_validated(chain[1].clone()),
        Err(DbError::MissingParent(chain[1].id()))
    );
    for block in &chain {
        store.insert_validated(block.clone()).unwrap();
    }
    store.insert_validated(chain[0].clone()).unwrap();

    let validator = net.block_validator();
    let parent = chain[0].as_parent();
    let qc1 = net.full_qc(chain[0].round(), chain[0].id());
    let fork = net.block(
        &parent,
        ParentCertificate::Quorum(qc1),
        Round::new(9),
        Payload::new(vec![b"fork".to_vec()]),
    );
    let fork = validator.validate_block(fork, &parent).unwrap();
    store.insert_validated(fork.clone()).unwrap();

    let certs = net.cert_verifier();
    let qc = certs
        .verify_qc(&net.full_qc(chain[3].round(), chain[3].id()))
        .unwrap();
    store.index_qc(qc.clone()).unwrap();
    assert_eq!(store.qc_for(&chain[3].id()), Ok(Some(qc.clone())));
    let genesis_qc = certs.verify_qc(&net.full_qc(Round::new(1), net.genesis().genesis_id()));
    if let Ok(genesis_qc) = genesis_qc {
        assert!(store.index_qc(genesis_qc).is_err());
    }

    // Pending blocks and QCs survive a clean reopen (revalidated in full).
    drop(store);
    let mut store = open();
    assert_eq!(store.pending_len(), 5);
    assert_eq!(store.get(&fork.id()), Ok(Some(fork.clone())));
    assert_eq!(store.qc_for(&chain[3].id()), Ok(Some(qc)));

    let proof = |tip| net.commit_proof(&chain, tip);
    let batch = ids(&chain[..3]);
    assert_eq!(
        store.finalize(CommitId::new(1), &[chain[1].id()], proof(1)),
        Err(DbError::NotExtendingFinalized {
            block: chain[1].id()
        })
    );
    assert_eq!(
        store.finalize(CommitId::new(1), &[batch[0], batch[1], fork.id()], proof(2)),
        Err(DbError::NotExtendingFinalized { block: fork.id() })
    );
    assert_eq!(
        store.finalize(CommitId::new(1), &batch, proof(1)),
        Err(DbError::BadProof { tip: batch[2] })
    );
    assert_eq!(
        store.finalized_tip(),
        Ok((Height::ZERO, net.genesis().genesis_id()))
    );
    store.finalize(CommitId::new(1), &batch, proof(2)).unwrap();

    drop(store);
    let mut store = open();
    assert_eq!(store.finalized_tip(), Ok((Height::new(3), batch[2])));
    assert_eq!(store.commit_proof(Height::new(3)), Ok(Some(proof(2))));
    assert_eq!(
        store.commit_proof(Height::new(2)),
        Ok(None),
        "only batch tips"
    );
    assert_eq!(store.finalized_at(Height::new(2)), Ok(Some(batch[1])));
    assert_eq!(
        store.finalized_at(Height::ZERO),
        Ok(Some(net.genesis().genesis_id()))
    );
    for block in &chain[..3] {
        assert_eq!(store.get(&block.id()), Ok(Some(block.clone())));
    }
    let (range, range_proof) = store.range(Height::new(2), Height::new(2)).unwrap();
    assert_eq!(range, chain[1..3], "up to the batch tip");
    assert_eq!(range_proof, proof(2));

    assert_eq!(
        store.prune(Height::new(4)),
        Err(DbError::PruneAboveFinalized {
            retain_from: Height::new(4),
            tip: Height::new(3)
        })
    );
    // The fork, at or below the finalized tip, was dropped when the store
    // reopened (it no longer connects); pruning removes block 1.
    assert_eq!(store.get(&fork.id()), Ok(None));
    assert_eq!(store.prune(Height::new(2)), Ok(1));
    assert_eq!(store.get(&batch[0]), Ok(None));
    assert_eq!(store.get(&chain[3].id()), Ok(Some(chain[3].clone())));
    assert_eq!(store.finalized_at(Height::new(1)), Ok(None));
    assert!(matches!(
        store.range(Height::new(1), Height::new(3)),
        Err(DbError::NotRetained { .. })
    ));
    drop(store);
    let mut store = open();
    assert_eq!(store.get(&batch[1]), Ok(Some(chain[1].clone())));
    assert_eq!(store.pending_len(), 1);
    store.prune(Height::new(3)).unwrap();
    assert_eq!(
        store.commit_proof(Height::new(3)),
        Ok(Some(proof(2))),
        "kept at the tip"
    );
    assert_eq!(store.get(&batch[2]), Ok(Some(chain[2].clone())));
}

#[test]
fn a_directory_is_locked_and_bound_to_its_chain() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let tmp = TempDir::new("dir");
    let dir = DataDir::open(tmp.path(), net.context()).unwrap();
    assert!(matches!(
        DataDir::open(tmp.path(), net.context()),
        Err(DirError::Locked(_))
    ));
    drop(dir);
    let other = TestNetwork::new(&[1, 1, 1, 2]);
    assert!(matches!(
        DataDir::open(tmp.path(), other.context()),
        Err(DirError::WrongChain { .. })
    ));
    std::fs::write(tmp.path().join("MANIFEST"), "something else\n").unwrap();
    assert!(matches!(
        DataDir::open(tmp.path(), net.context()),
        Err(DirError::Format(_))
    ));
}

/// Inserts and finalizes `batches` (each a count of blocks) over `chain`
/// from the store's tip, and returns the last height acknowledged as final.
fn drive(
    net: &TestNetwork,
    chain: &[ValidatedBlock],
    store: &mut BlockDb<impl sagittarius_types::Hasher, impl sagittarius_types::Verifier>,
    batches: &[usize],
) -> Height {
    let mut acked = store.finalized_tip().map_or(Height::ZERO, |(h, _)| h);
    let mut done = usize::try_from(acked.get()).unwrap();
    for &n in batches {
        let end = (done + n).min(chain.len() - 1);
        if end <= done {
            break;
        }
        for block in &chain[done..end] {
            if store.insert_validated(block.clone()).is_err() {
                return acked;
            }
        }
        let batch = ids(&chain[done..end]);
        if store
            .finalize(CommitId::new(1), &batch, net.commit_proof(chain, end - 1))
            .is_err()
        {
            return acked;
        }
        done = end;
        acked = Height::new(end as u64);
    }
    acked
}

/// D-81: whatever part of the unsynced writes a power cut keeps, the store
/// reopens at a tip no lower than the last acknowledged finality, and every
/// finalized block reads back exactly.
#[test]
fn power_cuts_keep_acknowledged_finality() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let chain = net.chain(40);
    for seed in 0..60 {
        let mut rng = Rng::new(seed);
        let backend = FaultyBackend::new();
        let mut store = BlockDb::open_with_backend(backend.clone(), net.block_validator()).unwrap();
        // A few batches without faults, then a power cut somewhere in the
        // next ones.
        let before = drive(&net, &chain, &mut store, &[3, 2]);
        backend.cut_power_after(rng.below(120) as u64);
        let acked = drive(&net, &chain, &mut store, &[1, 4, 2, 3, 5, 1, 2]);
        assert!(acked >= before);
        drop(store);
        let crashed = backend.crash(&mut rng);
        let store = BlockDb::open_with_backend(crashed, net.block_validator())
            .unwrap_or_else(|e| panic!("seed {seed}: {e}"));
        let (tip, tip_id) = store.finalized_tip().unwrap();
        assert!(
            tip >= acked,
            "seed {seed}: tip {tip} below acknowledged {acked}"
        );
        let tip_index = usize::try_from(tip.get()).unwrap();
        assert_eq!(tip_id, chain[tip_index - 1].id(), "seed {seed}");
        for block in &chain[..tip_index] {
            assert_eq!(
                store.get(&block.id()),
                Ok(Some(block.clone())),
                "seed {seed}"
            );
        }
    }
}

/// D-80: a flipped bit anywhere in the database file is refused, stops the
/// engine (a panic inside `redb`, which checksums only its tree roots), or has
/// no effect; it never yields a different block.
#[test]
fn flipped_bits_never_yield_other_blocks() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let chain = net.chain(12);
    let backend = FaultyBackend::new();
    let mut store = BlockDb::open_with_backend(backend.clone(), net.block_validator()).unwrap();
    let tip = drive(&net, &chain, &mut store, &[4, 3, 4]);
    assert_eq!(tip, Height::new(11));
    drop(store);
    // Flips land on bytes in use: the image is mostly zeroed free pages.
    let used: Vec<usize> = (0..)
        .zip(backend.image())
        .filter_map(|(i, b)| (b != 0).then_some(i))
        .collect();
    let mut rng = Rng::new(3);
    let (mut refused, mut harmless, mut panicked) = (0, 0, 0);
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    // Each trial opens the store and verifies every block.
    for _ in 0..600 {
        let offset = used[rng.below(used.len())];
        let copy = backend.crash(&mut rng);
        copy.flip(offset, u8::try_from(offset % 8).unwrap());
        let outcome = std::panic::catch_unwind(|| {
            let Ok(store) = BlockDb::open_with_backend(copy, net.block_validator()) else {
                return false;
            };
            let mut all_ok = true;
            for block in &chain[..11] {
                match store.get(&block.id()) {
                    Ok(Some(b)) => assert_eq!(&b, block, "offset {offset}: other data"),
                    Ok(None) | Err(_) => all_ok = false,
                }
            }
            if let Ok(Some(p)) = store.commit_proof(tip) {
                assert_eq!(
                    p,
                    net.commit_proof(&chain, 10),
                    "offset {offset}: other proof"
                );
            }
            all_ok
        });
        match outcome {
            Ok(true) => harmless += 1,
            Ok(false) => refused += 1,
            Err(panic) => {
                let message = panic.downcast_ref::<String>().cloned().unwrap_or_default();
                assert!(!message.contains("other "), "{message}");
                panicked += 1;
            }
        }
    }
    std::panic::set_hook(hook);
    assert!(
        refused > 0 && harmless > 0,
        "{refused} refused, {harmless} harmless"
    );
    eprintln!("{refused} refused, {panicked} stopped the engine, {harmless} harmless");
}

/// A sync failure stops the store; reopening finds the last durable state.
#[test]
fn a_failed_sync_stops_the_store() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let chain = net.chain(6);
    let backend = FaultyBackend::new();
    let mut store = BlockDb::open_with_backend(backend.clone(), net.block_validator()).unwrap();
    for block in &chain[..4] {
        store.insert_validated(block.clone()).unwrap();
    }
    store
        .finalize(
            CommitId::new(1),
            &ids(&chain[..2]),
            net.commit_proof(&chain, 1),
        )
        .unwrap();
    backend.fail_syncs(1);
    assert!(matches!(
        store.finalize(
            CommitId::new(2),
            &ids(&chain[2..4]),
            net.commit_proof(&chain, 3)
        ),
        Err(DbError::Db(_))
    ));
    assert!(store.is_failed());
    assert_eq!(
        store.insert_validated(chain[4].clone()),
        Err(DbError::Failed)
    );
    drop(store);
    let store =
        BlockDb::open_with_backend(backend.crash(&mut Rng::new(5)), net.block_validator()).unwrap();
    let (tip, _) = store.finalized_tip().unwrap();
    assert!(tip == Height::new(2) || tip == Height::new(4));
}

/// D-100: executor snapshots are stored durably at finalized heights only,
/// the newest two are kept, and they survive reopening.
#[test]
fn snapshots_are_kept_newest_first_at_finalized_heights() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let tmp = TempDir::new("snapshots");
    let dir = DataDir::open(tmp.path(), net.context()).unwrap();
    let open = || BlockDb::open(&dir.blocks_path(), net.block_validator()).unwrap();
    let chain = net.chain(5);
    let mut store = open();
    assert_eq!(store.snapshots(), Ok(vec![]));
    assert!(matches!(
        store.put_snapshot(Height::new(1), b"early"),
        Err(DbError::NotRetained { .. })
    ));
    for block in &chain {
        store.insert_validated(block.clone()).unwrap();
    }
    store
        .finalize(
            CommitId::new(1),
            &ids(&chain[..4]),
            net.commit_proof(&chain, 3),
        )
        .unwrap();
    assert!(store.put_snapshot(Height::ZERO, b"genesis").is_err());
    assert!(store.put_snapshot(Height::new(5), b"above").is_err());
    for h in 1..=3 {
        store
            .put_snapshot(Height::new(h), format!("s{h}").as_bytes())
            .unwrap();
    }
    drop(store);
    let mut store = open();
    assert_eq!(
        store.snapshots(),
        Ok(vec![
            (Height::new(3), b"s3".to_vec()),
            (Height::new(2), b"s2".to_vec())
        ])
    );
    store.put_snapshot(Height::new(4), b"s4").unwrap();
    assert_eq!(
        store
            .snapshots()
            .unwrap()
            .iter()
            .map(|(h, _)| h.get())
            .collect::<Vec<_>>(),
        vec![4, 3]
    );
}

/// D-127, D-203: both certificate tables keep the newest
/// `STATE_CERTS_KEPT` and those at snapshot heights, each on its own, across
/// reopening.
#[test]
fn certificates_of_both_commitments_are_kept_newest_and_at_snapshots() {
    use sagittarius_storage::STATE_CERTS_KEPT;
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let tmp = TempDir::new("cert-retention");
    let dir = DataDir::open(tmp.path(), net.context()).unwrap();
    let open = || BlockDb::open(&dir.blocks_path(), net.block_validator()).unwrap();
    let chain = net.chain(3);
    let mut store = open();
    for block in &chain {
        store.insert_validated(block.clone()).unwrap();
    }
    store
        .finalize(
            CommitId::new(1),
            &ids(&chain[..2]),
            net.commit_proof(&chain, 1),
        )
        .unwrap();
    store.put_snapshot(Height::new(1), b"s1").unwrap();
    let count = u64::try_from(STATE_CERTS_KEPT).unwrap() + 5;
    for h in 1..=count {
        store.put_state_cert(Height::new(h), b"lt").unwrap();
        if h % 2 == 1 {
            store.put_tree_cert(Height::new(h), b"tree").unwrap();
        }
    }
    drop(store);
    let store = open();
    let lowest_kept = count - u64::try_from(STATE_CERTS_KEPT).unwrap() + 1;
    // Height 1 holds the snapshot: both of its certificates stay.
    assert_eq!(store.state_cert(Height::new(1)), Ok(Some(b"lt".to_vec())));
    assert_eq!(store.tree_cert(Height::new(1)), Ok(Some(b"tree".to_vec())));
    assert_eq!(store.state_cert(Height::new(2)), Ok(None));
    assert_eq!(store.state_cert(Height::new(lowest_kept - 1)), Ok(None));
    assert!(
        store
            .state_cert(Height::new(lowest_kept))
            .unwrap()
            .is_some()
    );
    // The tree table counts its own entries: half as many were written, so
    // none above the snapshot was dropped.
    assert_eq!(store.tree_cert(Height::new(3)), Ok(Some(b"tree".to_vec())));
    assert_eq!(store.tree_cert(Height::new(4)), Ok(None));
    assert_eq!(
        store.latest_tree_cert(),
        Ok(Some((Height::new(count), b"tree".to_vec())))
    );
    assert_eq!(
        store.latest_state_cert(),
        Ok(Some((Height::new(count), b"lt".to_vec())))
    );
}

/// D-127, D-130: certificates are kept, and a certified checkpoint replaces
/// the finalized history with a later range, across reopening.
#[test]
#[allow(clippy::too_many_lines)]
fn a_certified_checkpoint_becomes_the_new_finalized_base() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let tmp = TempDir::new("base");
    let dir = DataDir::open(tmp.path(), net.context()).unwrap();
    let open = || BlockDb::open(&dir.blocks_path(), net.block_validator()).unwrap();
    let chain = net.chain(30);
    let mut store = open();
    // An old, short history: blocks 1 to 3 finalized, 4 pending.
    for block in &chain[..4] {
        store.insert_validated(block.clone()).unwrap();
    }
    store
        .finalize(
            CommitId::new(1),
            &ids(&chain[..3]),
            net.commit_proof(&chain, 2),
        )
        .unwrap();
    store.put_snapshot(Height::new(2), b"old").unwrap();
    store.put_state_cert(Height::new(2), b"old cert").unwrap();
    store.put_tree_cert(Height::new(2), b"old tree").unwrap();
    assert_eq!(
        store.state_cert(Height::new(2)),
        Ok(Some(b"old cert".to_vec()))
    );

    // A later range 11..=25 proven final, with the snapshot at 20.
    let range = &chain[10..25];
    let proof = net.commit_proof(&chain, 24);
    assert!(
        store
            .install_base(
                &[],
                range,
                &net.commit_proof(&chain, 20),
                Height::new(20),
                b"s",
                b"c",
                None
            )
            .is_err(),
        "the proof must be for the range's last block"
    );
    assert!(
        store
            .install_base(&[], range, &proof, Height::new(26), b"s", b"c", None)
            .is_err(),
        "the snapshot must be inside the range"
    );
    store
        .install_base(
            &[],
            range,
            &proof,
            Height::new(20),
            b"snap",
            b"cert",
            Some(b"tree"),
        )
        .unwrap();
    drop(store);
    let mut store = open();
    assert_eq!(store.finalized_tip(), Ok((Height::new(25), chain[24].id())));
    assert_eq!(store.finalized_at(Height::new(3)), Ok(None));
    assert_eq!(
        store.finalized_at(Height::new(11)),
        Ok(Some(chain[10].id()))
    );
    assert_eq!(
        store.finalized_range(Height::new(2), Height::new(4)),
        Ok(None)
    );
    assert_eq!(
        store
            .finalized_range(Height::new(11), Height::new(25))
            .unwrap()
            .map(|b| ids(&b)),
        Some(ids(range))
    );
    assert_eq!(
        store.snapshots(),
        Ok(vec![(Height::new(20), b"snap".to_vec())])
    );
    assert_eq!(store.state_cert(Height::new(2)), Ok(None));
    assert_eq!(
        store.latest_state_cert(),
        Ok(Some((Height::new(20), b"cert".to_vec())))
    );
    // D-203: the commitment 2 certificate is replaced with the base too.
    assert_eq!(store.tree_cert(Height::new(2)), Ok(None));
    assert_eq!(
        store.latest_tree_cert(),
        Ok(Some((Height::new(20), b"tree".to_vec())))
    );
    assert_eq!(store.pending_len(), 0);
    // The chain continues on top of the new base.
    for block in &chain[25..29] {
        store.insert_validated(block.clone()).unwrap();
    }
    store
        .finalize(
            CommitId::new(2),
            &ids(&chain[25..28]),
            net.commit_proof(&chain, 27),
        )
        .unwrap();
    assert_eq!(store.finalized_tip().unwrap().0, Height::new(28));
    // An older range is refused once the store is past it.
    assert!(
        store
            .install_base(&[], range, &proof, Height::new(20), b"s", b"c", None)
            .is_err()
    );
}
