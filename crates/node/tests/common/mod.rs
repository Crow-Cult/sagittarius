//! Shared helpers: a cluster of validators on loopback with their own data
//! directories.

#![allow(dead_code, unreachable_pub)]

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use sagittarius_network::NoiseKeys;
use sagittarius_node::{NodeError, NodeHandle, NodeSpec, Status, start};
use sagittarius_storage::{BlockDb, DataDir};
use sagittarius_testkit::TestNetwork;
use sagittarius_types::{BlockId, BlockStore, Height, ProtocolLimits, Timing};

pub const FAST: Timing = Timing {
    delta_ms: 20,
    base_ms: 100,
    cap_ms: 2_000,
};
pub const WAIT: Duration = Duration::from_secs(60);

pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new(tag: &str) -> Self {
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

pub fn any_port() -> SocketAddr {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap()
}

/// A test network of equal validators with fast timing, and per-validator
/// addresses, Noise keys, and data directories.
pub struct Cluster {
    pub net: TestNetwork,
    pub addrs: BTreeMap<sagittarius_types::ValidatorId, SocketAddr>,
    pub keys: Vec<NoiseKeys>,
    pub dirs: Vec<TempDir>,
    /// D-100 checkpoint interval given to every node.
    pub checkpoint_every: u64,
}

impl Cluster {
    pub fn new(n: usize, tag: &str) -> Self {
        Self::with_limits(n, tag, ProtocolLimits::DEFAULT)
    }

    pub fn with_limits(n: usize, tag: &str, limits: ProtocolLimits) -> Self {
        let net = TestNetwork::with_params(&vec![1; n], FAST, limits);
        let addrs = (0..n).map(|i| (net.id(i), any_port())).collect();
        let keys = (0..n).map(|_| NoiseKeys::generate().unwrap()).collect();
        let dirs = (0..n).map(|i| TempDir::new(&format!("{tag}{i}"))).collect();
        Self {
            net,
            addrs,
            keys,
            dirs,
            checkpoint_every: sagittarius_node::runtime::CHECKPOINT_EVERY,
        }
    }

    pub fn spec(&self, i: usize) -> NodeSpec {
        let mut spec = NodeSpec::new(
            Arc::new(self.net.genesis().clone()),
            Arc::new(self.net.owned_signer(i)),
            self.keys[i].clone(),
            self.dirs[i].0.clone(),
            self.addrs[&self.net.id(i)],
        );
        spec.peers = self.addrs.clone();
        spec.backoff = (Duration::from_millis(10), Duration::from_millis(200));
        spec.checkpoint_every = self.checkpoint_every;
        spec
    }

    /// Starts node `i`, retrying while its address is still being released.
    pub async fn start(&self, i: usize) -> NodeHandle {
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
    pub fn finalized(&self, i: usize) -> Vec<BlockId> {
        let dir = DataDir::open(&self.dirs[i].0, self.net.context()).unwrap();
        let store = BlockDb::open(&dir.blocks_path(), self.net.block_validator()).unwrap();
        let (tip, _) = store.finalized_tip().unwrap();
        (1..=tip.get())
            .map(|h| store.finalized_at(Height::new(h)).unwrap().unwrap())
            .collect()
    }
}

pub async fn reach(node: &mut NodeHandle, height: u64) -> Status {
    node.wait_for(WAIT, |s| s.committed.get() >= height)
        .await
        .unwrap_or_else(|s| panic!("stuck below {height}: {s:?}"))
}

/// Every pair of stores agrees on every height both have finalized.
pub fn assert_one_chain(chains: &[Vec<BlockId>]) {
    for (i, a) in chains.iter().enumerate() {
        for b in &chains[i + 1..] {
            let common = a.len().min(b.len());
            assert_eq!(a[..common], b[..common], "finalized chains diverge");
        }
    }
}
