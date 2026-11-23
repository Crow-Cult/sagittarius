//! E6.4 in the node runtime: four validators on a version 2 chain close
//! epoch 0 at height 1,000 and run epoch 1 from its root (D-165, D-166); the
//! store records the handoff, and a validator killed inside epoch 1 restarts
//! there (D-167).

mod common;

use common::{Cluster, assert_one_chain, reach};
use sagittarius_storage::{BlockDb, DataDir};
use sagittarius_types::{BlockStore, EpochNumber, Height, ParentCertificate};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn four_nodes_cross_an_epoch_boundary_and_restart_inside_the_next() {
    let cluster = Cluster::v2(4, "epochs");
    let mut nodes = Vec::new();
    for i in 0..4 {
        nodes.push(cluster.start(i).await);
    }
    for node in &mut nodes {
        let s = reach(node, 1_010).await;
        assert_eq!(s.epoch, 1, "{s:?}");
        assert!(!s.halted && !s.journal_failed, "{s:?}");
    }
    let victim = nodes.remove(2);
    victim.kill().await;
    let down = nodes[0].status().committed.get();
    for node in &mut nodes {
        reach(node, down + 5).await;
    }
    let mut node = cluster.start(2).await;
    let s = node
        .wait_for(common::WAIT, |s| s.started)
        .await
        .expect("started");
    assert_eq!(s.epoch, 1, "{s:?}");
    let target = nodes[0].status().committed.get() + 5;
    reach(&mut node, target).await;
    node.stop().await.unwrap();
    for n in nodes {
        n.stop().await.unwrap();
    }
    let chains: Vec<_> = (0..4).map(|i| cluster.finalized(i)).collect();
    assert_one_chain(&chains);

    // Every store: epoch 1 rooted at block 1,000, which its first block
    // extends by `EpochStart(1)`; the closing proof bridges the suffix if
    // the commit tip was above the boundary.
    for i in 0..4 {
        let dir = DataDir::open(&cluster.dirs[i].0, cluster.net.context()).unwrap();
        let store = BlockDb::open(&dir.blocks_path(), cluster.net.block_validator()).unwrap();
        assert_eq!(store.epoch(), EpochNumber::new(1));
        let root = store.finalized_at(Height::new(1_000)).unwrap().unwrap();
        assert_eq!(store.validator().certs().root(), root);
        let blocks = store
            .finalized_range(Height::new(999), Height::new(1_002))
            .unwrap()
            .unwrap();
        assert_eq!(blocks[1].header().epoch, EpochNumber::ZERO);
        assert_eq!(blocks[2].header().epoch, EpochNumber::new(1));
        assert_eq!(
            blocks[2].header().justify,
            ParentCertificate::EpochStart(EpochNumber::new(1))
        );
        assert_eq!(blocks[2].header().parent_id, root);
        if let Some(proof) = store.commit_proof(Height::new(1_000)).unwrap() {
            assert!(proof.proves(&root));
            assert!(
                proof
                    .bridge
                    .iter()
                    .all(|b| b.payload().transactions().is_empty())
            );
        }
    }
}
