//! D-153, D-168: a follower's check of a committed range without a block
//! tree: it extends the finalized tip, is anchored by the last block's QC,
//! proves its blocks final by C1, and finalizes nothing above an epoch's
//! boundary (the suffix is the proof's bridge).

use sagittarius_consensus::{CommittedError, verify_committed};
use sagittarius_testkit::TestNetwork;
use sagittarius_types::{
    EpochNumber, ParentCertificate, ParentRef, Payload, Round, SyncResponse, ValidatedBlock,
};

fn response(blocks: &[ValidatedBlock], net: &TestNetwork, epoch: EpochNumber) -> SyncResponse {
    let last = blocks.last().unwrap();
    SyncResponse {
        request_id: sagittarius_types::RequestId::new(1),
        blocks: blocks.iter().map(ValidatedBlock::to_block).collect(),
        tip_qc: Some(net.qc_in(epoch, last.round(), last.id(), 0..net.len())),
        certificates: Vec::new(),
    }
}

#[test]
fn a_range_is_final_up_to_the_childs_parent() {
    let net = TestNetwork::new(&[1, 2, 3, 4]);
    let chain = net.chain(10);
    let validator = net.block_validator();
    let tip = chain[2].as_parent();
    let ok = verify_committed(
        &validator,
        &tip,
        &response(&chain[3..8], &net, EpochNumber::ZERO),
    )
    .unwrap();
    assert_eq!(
        ok.blocks
            .iter()
            .map(|b| b.height().get())
            .collect::<Vec<_>>(),
        vec![4, 5, 6, 7]
    );
    assert!(ok.proof.proves(&chain[6].id()));
    assert!(ok.proof.bridge.is_empty());

    // From genesis too.
    let genesis = net.genesis_parent();
    assert!(
        verify_committed(
            &validator,
            &genesis,
            &response(&chain[..3], &net, EpochNumber::ZERO)
        )
        .is_ok()
    );

    // Not the tip's child.
    assert_eq!(
        verify_committed(
            &validator,
            &chain[1].as_parent(),
            &response(&chain[3..8], &net, EpochNumber::ZERO)
        )
        .unwrap_err(),
        CommittedError::NotExtending
    );
    // No QC, no blocks.
    let mut bare = response(&chain[3..8], &net, EpochNumber::ZERO);
    bare.tip_qc = None;
    assert_eq!(
        verify_committed(&validator, &tip, &bare).unwrap_err(),
        CommittedError::Empty
    );
    let mut none = response(&chain[3..8], &net, EpochNumber::ZERO);
    none.blocks.clear();
    assert_eq!(
        verify_committed(&validator, &tip, &none).unwrap_err(),
        CommittedError::Empty
    );
    // A QC below quorum, or for another block.
    let mut weak = response(&chain[3..8], &net, EpochNumber::ZERO);
    weak.tip_qc = Some(net.qc(chain[7].round(), chain[7].id(), [0, 1]));
    assert!(matches!(
        verify_committed(&validator, &tip, &weak),
        Err(CommittedError::Qc(_))
    ));
    let mut other = response(&chain[3..8], &net, EpochNumber::ZERO);
    other.tip_qc = Some(net.full_qc(chain[8].round(), chain[8].id()));
    assert!(matches!(
        verify_committed(&validator, &tip, &other),
        Err(CommittedError::Anchor(_))
    ));
    // A block changed in the middle breaks the anchored chain.
    let mut tampered = response(&chain[3..8], &net, EpochNumber::ZERO);
    tampered.blocks[1].payload = Payload::new(vec![vec![9]]);
    assert!(matches!(
        verify_committed(&validator, &tip, &tampered),
        Err(CommittedError::Anchor(_))
    ));
}

/// The last block certified in a view that does not follow its parent's
/// proves nothing final (C1 needs consecutive views).
#[test]
fn a_gap_before_the_last_block_proves_nothing() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let chain = net.chain(3);
    let validator = net.block_validator();
    let parent = chain[2].as_parent();
    let justify = ParentCertificate::Quorum(net.full_qc(parent.round, parent.id));
    let late = net.block(
        &parent,
        justify,
        Round::new(parent.round.get() + 2),
        Payload::new(Vec::new()),
    );
    let late = validator.validate_block(late, &parent).unwrap();
    let blocks = [chain[1].clone(), chain[2].clone(), late];
    assert_eq!(
        verify_committed(
            &validator,
            &chain[0].as_parent(),
            &response(&blocks, &net, EpochNumber::ZERO)
        )
        .unwrap_err(),
        CommittedError::NotProven
    );
}

/// D-168: above the boundary the range's blocks are the bridge, not final;
/// a range of suffix blocks only adds nothing.
#[test]
fn the_suffix_is_the_bridge_and_never_final() {
    let net = TestNetwork::v2(&[1, 1, 1, 1]);
    let chain = net.epoch_chain(1_000);
    let validator = net.block_validator();
    let mut parent = chain[999].as_parent();
    let mut suffix: Vec<ValidatedBlock> = Vec::new();
    for _ in 0..2 {
        let justify = ParentCertificate::Quorum(net.qc_in(
            EpochNumber::ZERO,
            parent.round,
            parent.id,
            0..net.len(),
        ));
        let mut block = net.block(
            &parent,
            justify,
            Round::new(parent.round.get() + 1),
            Payload::new(Vec::new()),
        );
        block.header.epoch = EpochNumber::ZERO;
        let block = validator.validate_block(block, &parent).unwrap();
        parent = block.as_parent();
        suffix.push(block);
    }
    let blocks: Vec<ValidatedBlock> = chain[995..].iter().chain(&suffix).cloned().collect();
    let ok = verify_committed(
        &validator,
        &chain[994].as_parent(),
        &response(&blocks, &net, EpochNumber::ZERO),
    )
    .unwrap();
    assert_eq!(ok.blocks.last().unwrap().id(), chain[999].id());
    assert_eq!(ok.proof.bridge, vec![suffix[0].clone()]);
    assert!(ok.proof.proves(&chain[999].id()));
    // Already at the boundary: the suffix proves nothing new.
    assert_eq!(
        verify_committed(
            &validator,
            &chain[999].as_parent(),
            &response(&suffix, &net, EpochNumber::ZERO)
        )
        .unwrap_err(),
        CommittedError::NothingNew
    );
    // Epoch 1's blocks are checked under epoch 1's set, from its root.
    let longer = net.epoch_chain(1_003);
    let e1 = net.validator_in(EpochNumber::new(1), longer[999].id());
    let root = ParentRef {
        round: Round::ZERO,
        ..longer[999].as_parent()
    };
    let ok = verify_committed(
        &e1,
        &root,
        &response(&longer[1_000..], &net, EpochNumber::new(1)),
    )
    .unwrap();
    assert_eq!(ok.blocks.len(), 2);
    assert!(matches!(
        verify_committed(
            &validator,
            &root,
            &response(&longer[1_000..], &net, EpochNumber::new(1))
        ),
        Err(CommittedError::Qc(_))
    ));
}
