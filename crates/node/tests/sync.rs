//! E4.3 end to end: validators in one process over loopback TCP, each with
//! its own data directory. They commit and agree; a node started late syncs
//! from genesis through verified committed ranges (D-60, D-83, D-84); a
//! killed node restarts at its durable tip and lock (D-85); sync answers from
//! peers that were not asked never reach the reducer (D-84).

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use sagittarius_network::{Config, FrameLimits, Identity, Local, NoiseKeys, Transport};
use sagittarius_node::{NodeError, NodeHandle, NodeSpec, Status, start};
use sagittarius_storage::{BlockDb, DataDir, DirError};
use sagittarius_testkit::TestNetwork;
use sagittarius_types::{
    BlockId, BlockStore, ConsensusMsg, Height, ProtocolLimits, RequestId, SyncResponse, Timing,
};

const FAST: Timing = Timing {
    delta_ms: 20,
    base_ms: 100,
    cap_ms: 2_000,
};
const WAIT: Duration = Duration::from_secs(60);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("sagittarius-node-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn any_port() -> SocketAddr {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap()
}

/// A test network of equal validators with fast timing, and per-validator
/// addresses, Noise keys, and data directories.
struct Cluster {
    net: TestNetwork,
    addrs: BTreeMap<sagittarius_types::ValidatorId, SocketAddr>,
    keys: Vec<NoiseKeys>,
    dirs: Vec<TempDir>,
}

impl Cluster {
    fn new(n: usize, tag: &str) -> Self {
        Self::with_limits(n, tag, ProtocolLimits::DEFAULT)
    }

    fn with_limits(n: usize, tag: &str, limits: ProtocolLimits) -> Self {
        let net = TestNetwork::with_params(&vec![1; n], FAST, limits);
        let addrs = (0..n).map(|i| (net.id(i), any_port())).collect();
        let keys = (0..n).map(|_| NoiseKeys::generate().unwrap()).collect();
        let dirs = (0..n).map(|i| TempDir::new(&format!("{tag}{i}"))).collect();
        Self {
            net,
            addrs,
            keys,
            dirs,
        }
    }

    fn spec(&self, i: usize) -> NodeSpec {
        let mut spec = NodeSpec::new(
            Arc::new(self.net.genesis().clone()),
            Arc::new(self.net.owned_signer(i)),
            self.keys[i].clone(),
            self.dirs[i].0.clone(),
            self.addrs[&self.net.id(i)],
        );
        spec.peers = self.addrs.clone();
        spec.backoff = (Duration::from_millis(10), Duration::from_millis(200));
        spec
    }

    /// Starts node `i`, retrying while its address is still being released.
    async fn start(&self, i: usize) -> NodeHandle {
        let mut last = None;
        for _ in 0..50 {
            match start(self.spec(i)).await {
                Ok(node) => return node,
                Err(NodeError::Transport(e)) => {
                    last = Some(e);
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                Err(e) => panic!("node {i}: {e}"),
            }
        }
        panic!("node {i}: {last:?}");
    }

    /// The finalized block IDs in node `i`'s store, from height 1.
    fn finalized(&self, i: usize) -> Vec<BlockId> {
        let dir = DataDir::open(&self.dirs[i].0, self.net.context()).unwrap();
        let store = BlockDb::open(&dir.blocks_path(), self.net.block_validator()).unwrap();
        let (tip, _) = store.finalized_tip().unwrap();
        (1..=tip.get())
            .map(|h| store.finalized_at(Height::new(h)).unwrap().unwrap())
            .collect()
    }
}

async fn reach(node: &mut NodeHandle, height: u64) -> Status {
    node.wait_for(WAIT, |s| s.committed.get() >= height)
        .await
        .unwrap_or_else(|s| panic!("stuck below {height}: {s:?}"))
}

/// Every pair of stores agrees on every height both have finalized.
fn assert_one_chain(chains: &[Vec<BlockId>]) {
    for (i, a) in chains.iter().enumerate() {
        for b in &chains[i + 1..] {
            let common = a.len().min(b.len());
            assert_eq!(a[..common], b[..common], "finalized chains diverge");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn four_nodes_commit_one_chain_and_execute_it() {
    let cluster = Cluster::new(4, "commit");
    let mut nodes = Vec::new();
    for i in 0..4 {
        nodes.push(cluster.start(i).await);
    }
    for node in &mut nodes {
        let s = reach(node, 12).await;
        assert!(!s.halted && !s.journal_failed, "{s:?}");
    }
    for node in nodes {
        let s = node.status();
        assert!(s.applied <= s.committed && s.applied.get() + 2 >= s.committed.get());
        node.stop().await.unwrap();
    }
    let chains: Vec<_> = (0..4).map(|i| cluster.finalized(i)).collect();
    assert!(chains.iter().all(|c| c.len() >= 12));
    assert_one_chain(&chains);
}

/// D-60, D-83, D-84: a validator that joins after its peers finalized many
/// sync windows catches up from genesis by committed ranges served from
/// their stores, verified by its own reducer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_started_late_syncs_from_genesis_by_ranges() {
    // A 16-block sync window, so four windows pass quickly while one
    // validator in four is missing (its views time out).
    let limits = ProtocolLimits {
        max_sync_blocks: 16,
        ..ProtocolLimits::DEFAULT
    };
    let cluster = Cluster::with_limits(4, "late", limits);
    let mut nodes = Vec::new();
    for i in 0..3 {
        nodes.push(cluster.start(i).await);
    }
    let windows = 4 * u64::from(cluster.net.genesis().limits().max_sync_blocks);
    for node in &mut nodes {
        reach(node, windows).await;
    }
    let mut late = cluster.start(3).await;
    let target = nodes[0].status().committed.get();
    let s = reach(&mut late, target).await;
    assert_eq!(s.replayed, 0, "a fresh store");
    assert!(s.range_fetches >= 2, "caught up by ranges: {s:?}");
    let served: u64 = nodes.iter().map(|n| n.status().ranges_served).sum();
    assert!(served >= 2, "{served} ranges served");
    // Then it keeps up with ordinary consensus.
    reach(&mut late, target + 10).await;
    let s = late.status();
    assert!(s.applied.get() + 2 >= s.committed.get(), "{s:?}");
    late.stop().await.unwrap();
    for node in nodes {
        node.stop().await.unwrap();
    }
    let chains: Vec<_> = (0..4).map(|i| cluster.finalized(i)).collect();
    assert!(chains[3].len() as u64 >= target);
    assert_one_chain(&chains);
}

/// D-85: a killed node restarts at no lower a finalized tip, last vote, and
/// lock than it had reported, replays its executor to the tip, and rejoins.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_killed_node_restarts_at_its_tip_and_lock() {
    let cluster = Cluster::new(4, "restart");
    let mut nodes = Vec::new();
    for i in 0..4 {
        nodes.push(cluster.start(i).await);
    }
    for node in &mut nodes {
        reach(node, 20).await;
    }
    let victim = nodes.remove(2);
    let before = victim.status();
    assert!(before.locked_view.get() > 0 && before.last_voted.get() > 0);
    victim.kill().await;

    // While it is down, the others go on (three of four is a quorum).
    let down = nodes[0].status().committed.get();
    for node in &mut nodes {
        reach(node, down + 5).await;
    }
    // The data directory is free again only once the old task is gone.
    let mut node = cluster.start(2).await;
    let after = node.wait_for(WAIT, |s| s.started).await.expect("started");
    assert!(after.committed >= before.committed, "{before:?} {after:?}");
    assert!(
        after.last_voted >= before.last_voted,
        "{before:?} {after:?}"
    );
    assert!(
        after.locked_view >= before.locked_view,
        "{before:?} {after:?}"
    );
    assert!(after.replayed >= before.committed.get());
    assert!(after.replayed <= after.committed.get());
    // It catches up and follows the chain again.
    let target = nodes[0].status().committed.get() + 5;
    reach(&mut node, target).await;
    node.stop().await.unwrap();
    for n in nodes {
        n.stop().await.unwrap();
    }
    let chains: Vec<_> = (0..4).map(|i| cluster.finalized(i)).collect();
    assert_one_chain(&chains);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_data_directory_runs_one_node() {
    let cluster = Cluster::new(4, "lock");
    let node = cluster.start(0).await;
    let mut spec = cluster.spec(0);
    spec.listen = any_port();
    assert!(matches!(
        start(spec).await,
        Err(NodeError::Dir(DirError::Locked(_)))
    ));
    let mut stranger = cluster.spec(0);
    stranger.signer = Arc::new(sagittarius_testkit::signer(99));
    stranger.data_dir = cluster.dirs[1].0.clone();
    assert!(matches!(
        start(stranger).await,
        Err(NodeError::NotAValidator)
    ));
    node.stop().await.unwrap();
}

/// D-84: a validator that answers fetches nobody sent it, to every node, is
/// ignored: the answers are dropped and counted, and the others commit.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sync_answers_from_peers_not_asked_are_dropped() {
    let cluster = Cluster::new(4, "rogue");
    let mut nodes = Vec::new();
    for i in 0..3 {
        nodes.push(cluster.start(i).await);
    }
    // Validator 3 runs a bare transport and only sends unsolicited answers.
    let net = &cluster.net;
    let keys = &cluster.keys[3];
    let local = Local {
        context: *net.context(),
        set: net.set().clone(),
        keys: keys.clone(),
        identity: Identity::sign(net.signer(3), net.context(), &keys.public),
        limits: FrameLimits::new(*net.genesis().limits()),
    };
    let mut config = Config::new(net.id(3), cluster.addrs[&net.id(3)]);
    config.peers = cluster.addrs.clone();
    config.backoff_min = Duration::from_millis(10);
    let (rogue, _inbox) = Transport::start(local, config).await.unwrap();
    let chain = net.chain(3);
    for round in 0..200u64 {
        let answer = SyncResponse {
            request_id: RequestId::new(round % 40 + 1),
            blocks: chain
                .iter()
                .map(sagittarius_types::ValidatedBlock::to_block)
                .collect(),
            tip_qc: Some(net.full_qc(chain[2].round(), chain[2].id())),
        };
        let _ = rogue.broadcast(&ConsensusMsg::SyncResponse(answer));
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    for node in &mut nodes {
        let s = reach(node, 10).await;
        assert!(s.sync_dropped > 0, "{s:?}");
    }
    rogue.shutdown().await;
    for node in nodes {
        node.stop().await.unwrap();
    }
}
