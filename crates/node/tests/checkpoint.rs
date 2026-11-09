//! D-100 end to end: validators write executor snapshots at finalized
//! heights; a killed node restarts from its newest snapshot, replays only
//! the blocks above it, and reaches the same state root as replay from
//! genesis; a corrupt snapshot is refused in favour of the older one.

mod common;

use std::time::Duration;

use common::{Cluster, WAIT, assert_one_chain, reach};
use sagittarius_crypto::{Blake3Hasher, Ed25519Verifier};
use sagittarius_execution::{Body, BodyLimits, KvExecutor, Op};
use sagittarius_node::api::hex;
use sagittarius_node::client::request;
use sagittarius_storage::{BlockDb, DataDir};
use sagittarius_testkit::signer;
use sagittarius_types::{BlockStore, Digest, Encode, Executor, Height, Transaction};
use serde_json::json;

const EVERY: u64 = 10;

/// The state root after `height`, replaying node `i`'s store from genesis.
fn root_from_genesis(cluster: &Cluster, i: usize, height: u64) -> Digest {
    let dir = DataDir::open(&cluster.dirs[i].0, cluster.net.context()).unwrap();
    let store = BlockDb::open(&dir.blocks_path(), cluster.net.block_validator()).unwrap();
    let mut exec = KvExecutor::new(
        Blake3Hasher,
        Ed25519Verifier,
        *cluster.net.context(),
        *cluster.net.genesis().limits(),
        BodyLimits::DEFAULT,
    );
    let blocks = store
        .finalized_range(Height::new(1), Height::new(height))
        .unwrap()
        .unwrap();
    let mut root = None;
    for block in &blocks {
        root = Some(exec.apply_committed(block).unwrap().state_root);
    }
    root.unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_resumes_from_the_newest_valid_checkpoint() {
    let mut cluster = Cluster::new(4, "checkpoint");
    cluster.checkpoint_every = EVERY;
    let mut nodes = Vec::new();
    for i in 0..4 {
        nodes.push(cluster.start(i).await);
    }
    reach(&mut nodes[0], 2).await;
    let api = nodes[0].api_addr.unwrap();
    for nonce in 0..12u64 {
        let body = Body::new(vec![Op::Put {
            key: format!("k{}", nonce % 5).into_bytes(),
            value: nonce.to_be_bytes().to_vec(),
        }])
        .to_canonical_bytes();
        let tx = Transaction::sign(&signer(100), cluster.net.context(), nonce, body)
            .to_canonical_bytes();
        let (code, reply) = request(
            api,
            "POST",
            "/tx",
            Some(&json!({ "tx": hex(&tx) })),
            Duration::from_secs(5),
        )
        .await
        .unwrap();
        assert_eq!(code, 200, "{reply}");
    }
    for node in &mut nodes {
        reach(node, 3 * EVERY + 2).await;
    }
    let victim = nodes.remove(2);
    assert!(
        victim.status().checkpoints_written >= 3,
        "{:?}",
        victim.status()
    );
    victim.kill().await;
    let down = nodes[0].status().committed.get();
    for node in &mut nodes {
        reach(node, down + 3).await;
    }

    // Restart: from the newest snapshot, replaying fewer than EVERY blocks
    // (plus what finalized while restoring).
    let mut node = cluster.start(2).await;
    let after = node.wait_for(WAIT, |s| s.started).await.expect("started");
    assert!(after.checkpoint >= 3 * EVERY, "{after:?}");
    assert_eq!(after.checkpoint % EVERY, 0);
    assert_eq!(
        after.checkpoint + after.replayed,
        after.applied.get(),
        "{after:?}"
    );
    assert!(after.replayed < EVERY + 2, "{after:?}");
    let target = nodes[0].status().committed.get() + 3;
    let resumed = reach(&mut node, target).await;
    let applied = resumed.applied.get();
    let root = resumed.state_root.unwrap();
    node.stop().await.unwrap();
    for n in nodes {
        n.stop().await.unwrap();
    }
    // The resumed executor agrees with replay from genesis.
    assert_eq!(root_from_genesis(&cluster, 2, applied), root);
    let chains: Vec<_> = (0..4).map(|i| cluster.finalized(i)).collect();
    assert_one_chain(&chains);

    // Corrupt the newest snapshot: the restart falls back to the older one.
    let (_, older) = {
        let dir = DataDir::open(&cluster.dirs[2].0, cluster.net.context()).unwrap();
        let mut store = BlockDb::open(&dir.blocks_path(), cluster.net.block_validator()).unwrap();
        let snapshots = store.snapshots().unwrap();
        assert_eq!(snapshots.len(), 2);
        let (height, mut bytes) = snapshots[0].clone();
        let last = bytes.len() - 1;
        bytes[last] ^= 1;
        store.put_snapshot(height, &bytes).unwrap();
        (height, snapshots[1].0)
    };
    let mut node = cluster.start(2).await;
    let s = node.wait_for(WAIT, |s| s.started).await.expect("started");
    assert_eq!(s.checkpoint, older.get(), "fell back: {s:?}");
    node.stop().await.unwrap();
}
