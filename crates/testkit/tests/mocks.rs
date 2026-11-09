use sagittarius_testkit::TestNetwork;
use sagittarius_testkit::mocks::{
    ExecutionError, JournalFault, JournalUnavailable, MemoryBlockStore, MemoryJournal,
    MockExecutor, StoreError,
};
use sagittarius_types::{
    BlockStore, CommitId, Executor, Height, JournalSequence, ParentCertificate, Payload, Round,
    SafetyJournal, ValidatedBlock,
};

#[test]
fn journal_keeps_exactly_the_durable_records_across_restart() {
    let mut journal = MemoryJournal::new();
    assert_eq!(journal.append("a"), Ok(JournalSequence::new(1)));

    journal.inject(JournalFault::BeforeWrite);
    assert_eq!(journal.append("lost"), Err(JournalUnavailable));

    journal.inject(JournalFault::AfterWrite);
    assert_eq!(journal.append("unacknowledged"), Err(JournalUnavailable));

    let restarted = journal.restart();
    assert_eq!(
        restarted.recover(),
        Ok(vec![
            (JournalSequence::new(1), "a"),
            (JournalSequence::new(2), "unacknowledged")
        ])
    );
    let mut restarted = restarted;
    assert_eq!(restarted.append("b"), Ok(JournalSequence::new(3)));
}

#[test]
fn store_finalizes_atomically_and_prunes_forks() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let chain = net.chain(4);
    let mut store = MemoryBlockStore::new(net.genesis().genesis_id());
    for block in &chain {
        store.insert_validated(block.clone()).unwrap();
    }

    // A fork at height 2 off block 1, in round 9.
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

    let qc = net
        .cert_verifier()
        .verify_qc(&net.full_qc(chain[3].round(), chain[3].id()))
        .unwrap();
    store.index_qc(qc.clone()).unwrap();
    assert_eq!(store.qc_for(&chain[3].id()), Ok(Some(qc)));

    // Skipping height 1 fails and changes nothing.
    let proof = |tip| net.commit_proof(&chain, tip);
    assert_eq!(
        store.finalize(CommitId::new(1), &[chain[1].id()], proof(1)),
        Err(StoreError::NotExtendingFinalized {
            block: chain[1].id()
        })
    );
    let ids: Vec<_> = chain[..3].iter().map(ValidatedBlock::id).collect();
    assert_eq!(
        store.finalize(CommitId::new(1), &[ids[0], ids[1], fork.id()], proof(2)),
        Err(StoreError::NotExtendingFinalized { block: fork.id() })
    );
    assert_eq!(
        store.finalized_tip(),
        Ok((Height::ZERO, net.genesis().genesis_id()))
    );

    // A proof for another block is refused, atomically.
    assert_eq!(
        store.finalize(CommitId::new(1), &ids, proof(1)),
        Err(StoreError::BadProof { tip: ids[2] })
    );
    assert_eq!(store.commit_proof(Height::new(3)), Ok(None));
    store.finalize(CommitId::new(1), &ids, proof(2)).unwrap();
    assert_eq!(store.finalized_tip(), Ok((Height::new(3), ids[2])));
    assert_eq!(store.commit_proof(Height::new(3)), Ok(Some(proof(2))));
    assert_eq!(
        store.commit_proof(Height::new(2)),
        Ok(None),
        "only batch tips"
    );
    assert_eq!(store.finalized_at(Height::new(2)), Ok(Some(ids[1])));

    assert_eq!(
        store.prune(Height::new(4)),
        Err(StoreError::PruneAboveFinalized {
            retain_from: Height::new(4),
            tip: Height::new(3)
        })
    );
    // Removes the fork and finalized block 1; keeps 2, 3, and unfinalized 4.
    assert_eq!(store.prune(Height::new(2)), Ok(2));
    assert_eq!(store.get(&fork.id()), Ok(None));
    assert_eq!(store.get(&ids[0]), Ok(None));
    assert!(store.get(&chain[3].id()).unwrap().is_some());
    assert_eq!(store.finalized_at(Height::new(1)), Ok(None));
    assert_eq!(store.finalized_tip(), Ok((Height::new(3), ids[2])));
    assert_eq!(store.commit_proof(Height::new(3)), Ok(Some(proof(2))));
    store.prune(Height::new(3)).unwrap();
    assert_eq!(
        store.commit_proof(Height::new(3)),
        Ok(Some(proof(2))),
        "kept at the tip"
    );
}

#[test]
fn commit_proofs_check_every_link() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let chain = net.chain(4);
    let good = net.commit_proof(&chain, 1);
    assert!(good.proves(&chain[1].id()));
    assert!(!good.proves(&chain[0].id()));
    // The child must be in the very next round (C1): chain[3] is not
    // chain[1]'s child at all.
    let mut skipped = good.clone();
    skipped.child = chain[3].clone();
    assert!(!skipped.proves(&chain[1].id()));
    let mut wrong_qc = good.clone();
    wrong_qc.child_qc = good.tip_qc.clone();
    assert!(!wrong_qc.proves(&chain[1].id()));
    let mut wrong_tip_qc = good;
    wrong_tip_qc.tip_qc = net.commit_proof(&chain, 0).tip_qc;
    assert!(!wrong_tip_qc.proves(&chain[1].id()));
}

#[test]
fn store_rejects_orphans_and_qcs_for_unknown_blocks() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let chain = net.chain(2);
    let mut store = MemoryBlockStore::new(net.genesis().genesis_id());
    assert_eq!(
        store.insert_validated(chain[1].clone()),
        Err(StoreError::MissingParent(chain[1].id()))
    );
    let qc = net
        .cert_verifier()
        .verify_qc(&net.full_qc(chain[0].round(), chain[0].id()))
        .unwrap();
    assert_eq!(
        store.index_qc(qc),
        Err(StoreError::UnknownBlock(chain[0].id()))
    );
}

#[test]
fn executor_applies_in_order_and_replays_idempotently() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let chain = net.chain(3);
    let mut executor = MockExecutor::new();
    assert_eq!(
        executor.apply_committed(&chain[1]),
        Err(ExecutionError::OutOfOrder {
            expected: Height::new(1),
            found: Height::new(2)
        })
    );
    let first = executor.apply_committed(&chain[0]).unwrap();
    assert_eq!(first.receipts, vec![8u32.to_be_bytes().to_vec()]);
    assert_eq!(executor.apply_committed(&chain[0]), Ok(first.clone()));
    let second = executor.apply_committed(&chain[1]).unwrap();
    assert_ne!(second.state_root, first.state_root);
    assert_eq!(executor.applied_height(), Height::new(2));

    let mut replay = MockExecutor::new();
    replay.apply_committed(&chain[0]).unwrap();
    assert_eq!(replay.apply_committed(&chain[1]), Ok(second));
}
