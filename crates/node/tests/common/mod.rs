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
use sagittarius_types::{BlockId, BlockStore, EpochNumber, Height, ProtocolLimits, Timing};

pub const FAST: Timing = Timing {
    delta_ms: 20,
    base_ms: 100,
    cap_ms: 2_000,
};
pub const WAIT: Duration = Duration::from_secs(60);
/// The bond asset of [`Cluster::exchange_v5`].
pub const STAKE: sagittarius_orderbook::AssetId = sagittarius_orderbook::AssetId(2);
/// What each operator holds, available, at genesis of [`Cluster::exchange_v5`].
pub const OPERATOR_FUNDS: u64 = 5_000;

/// Validator key `seed`'s ID.
pub fn validator_of(seed: u8) -> sagittarius_types::ValidatorId {
    use sagittarius_types::ValidatorIdScheme;
    sagittarius_types::HashedIds(&sagittarius_crypto::Blake3Hasher)
        .validator_id(&sagittarius_testkit::signer(seed).public_key())
}

/// The operator key of validator key `seed`, in [`Cluster::exchange_v5`].
pub fn operator_key(seed: u8) -> sagittarius_crypto::Ed25519Signer {
    sagittarius_testkit::signer(40 + seed)
}

pub fn operator_of(seed: u8) -> sagittarius_types::AccountId {
    sagittarius_types::account_id(
        &sagittarius_crypto::Blake3Hasher,
        &sagittarius_types::Signer::public_key(&operator_key(seed)),
    )
}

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
    /// D-130 checkpoint sync threshold given to every node.
    pub snapshot_sync_gap: u64,
}

impl Cluster {
    pub fn new(n: usize, tag: &str) -> Self {
        Self::with_limits(n, tag, ProtocolLimits::DEFAULT)
    }

    pub fn with_limits(n: usize, tag: &str, limits: ProtocolLimits) -> Self {
        Self::with_network(TestNetwork::with_params(&vec![1; n], FAST, limits), n, tag)
    }

    /// `n` validators running the exchange of `genesis` (D-123).
    pub fn exchange(n: usize, tag: &str, genesis: sagittarius_orderbook::ExchangeGenesis) -> Self {
        let net = TestNetwork::with_application(
            &vec![1; n],
            FAST,
            ProtocolLimits::DEFAULT,
            sagittarius_config::Application::Exchange(genesis),
        );
        Self::with_network(net, n, tag)
    }

    /// [`Cluster::exchange`] on a protocol version 2 chain (D-154): block
    /// timestamps, tagged payload entries, epoch length 1,000.
    pub fn exchange_v2(
        n: usize,
        tag: &str,
        genesis: sagittarius_orderbook::ExchangeGenesis,
    ) -> Self {
        let net = TestNetwork::with_version(
            &vec![1; n],
            FAST,
            ProtocolLimits::DEFAULT,
            sagittarius_config::Application::Exchange(genesis),
            Some(2),
        );
        Self::with_network(net, n, tag)
    }

    /// [`Cluster::exchange`] on a protocol version 3 chain (D-203): both
    /// commitments certified, epoch length 1,000.
    pub fn exchange_v3(
        n: usize,
        tag: &str,
        genesis: sagittarius_orderbook::ExchangeGenesis,
    ) -> Self {
        let net = TestNetwork::with_version(
            &vec![1; n],
            FAST,
            ProtocolLimits::DEFAULT,
            sagittarius_config::Application::Exchange(genesis),
            Some(3),
        );
        Self::with_network(net, n, tag)
    }

    /// [`Cluster::exchange`] on a protocol version 4 chain (D-212): wallet
    /// accounts and agent keys.
    pub fn exchange_v4(
        n: usize,
        tag: &str,
        genesis: sagittarius_orderbook::ExchangeGenesis,
    ) -> Self {
        let net = TestNetwork::with_version(
            &vec![1; n],
            FAST,
            ProtocolLimits::DEFAULT,
            sagittarius_config::Application::Exchange(genesis),
            Some(4),
        );
        Self::with_network(net, n, tag)
    }

    /// E9.3 (D-220): `n` validators of a protocol version 5 exchange, each
    /// bonded `bond` of [`STAKE`] in genesis, with an evidence window of a
    /// minute of block time.
    pub fn exchange_v5(n: usize, tag: &str, bond: u64) -> Self {
        Self::exchange_v5_with(n, tag, bond, 60_000, 120_000)
    }

    /// [`Cluster::exchange_v5`] with an evidence window of `window` and an
    /// unbonding period of `unbonding` milliseconds. Validator key `seed`'s
    /// operator is [`operator_key`]`(seed)`; operators 1 to 9 each hold
    /// [`OPERATOR_FUNDS`] of the bond asset at genesis.
    pub fn exchange_v5_with(n: usize, tag: &str, bond: u64, window: u64, unbonding: u64) -> Self {
        use sagittarius_orderbook::{BondGenesis, Bonding, GenesisBalance, GenesisStake};
        let mut stakes: Vec<_> = (1..=n)
            .map(|seed| {
                let seed = u8::try_from(seed).unwrap();
                (validator_of(seed), operator_of(seed))
            })
            .collect();
        stakes.sort();
        let mut exchange = sagittarius_orderbook::ExchangeGenesis::devnet([], 0, None);
        exchange.assets.push(sagittarius_orderbook::Asset {
            id: STAKE,
            symbol: b"STAKE".to_vec(),
            decimals: 0,
        });
        let mut funded: Vec<_> = (1..=9).map(operator_of).collect();
        funded.sort();
        exchange.balances = funded
            .into_iter()
            .map(|account| GenesisBalance {
                account,
                asset: STAKE,
                amount: OPERATOR_FUNDS,
            })
            .collect();
        exchange.bonding = Some(BondGenesis {
            bonding: Bonding {
                asset: STAKE,
                min_bond: 1_000,
                evidence_window_ms: window,
                unbonding_ms: unbonding,
            },
            validators: stakes
                .iter()
                .map(|&(validator, operator)| GenesisStake {
                    validator,
                    operator,
                    bond,
                })
                .collect(),
        });
        let net = TestNetwork::with_version(
            &vec![1; n],
            FAST,
            ProtocolLimits::DEFAULT,
            sagittarius_config::Application::Exchange(exchange),
            Some(5),
        );
        Self::with_network(net, n, tag)
    }

    /// The stopped node `i`'s block store.
    pub fn store(
        &self,
        i: usize,
    ) -> BlockDb<sagittarius_crypto::Blake3Hasher, sagittarius_crypto::Ed25519Verifier> {
        let dir = DataDir::open(&self.dirs[i].0, self.net.context()).unwrap();
        BlockDb::open(&dir.blocks_path(), self.net.block_validator()).unwrap()
    }

    /// `n` key-value validators on a protocol version 2 chain with epoch
    /// length 1,000 (D-150, D-154).
    pub fn v2(n: usize, tag: &str) -> Self {
        let net = TestNetwork::with_version(
            &vec![1; n],
            FAST,
            ProtocolLimits::DEFAULT,
            sagittarius_config::Application::KeyValue,
            Some(2),
        );
        Self::with_network(net, n, tag)
    }

    fn with_network(net: TestNetwork, n: usize, tag: &str) -> Self {
        let addrs = (0..n).map(|i| (net.id(i), any_port())).collect();
        let keys = (0..n).map(|_| NoiseKeys::generate().unwrap()).collect();
        let dirs = (0..n).map(|i| TempDir::new(&format!("{tag}{i}"))).collect();
        Self {
            net,
            addrs,
            keys,
            dirs,
            checkpoint_every: sagittarius_node::runtime::CHECKPOINT_EVERY,
            snapshot_sync_gap: sagittarius_node::runtime::CHECKPOINT_EVERY,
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
        spec.snapshot_sync_gap = self.snapshot_sync_gap;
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

    /// Node `i`'s executor after replaying its finalized blocks up to
    /// `height` from its store.
    pub fn replay(
        &self,
        i: usize,
        height: u64,
    ) -> sagittarius_config::AppExecutor<
        sagittarius_crypto::Blake3Hasher,
        sagittarius_crypto::Ed25519Verifier,
    > {
        use sagittarius_types::Executor;
        let dir = DataDir::open(&self.dirs[i].0, self.net.context()).unwrap();
        let store = BlockDb::open(&dir.blocks_path(), self.net.block_validator()).unwrap();
        let mut exec = sagittarius_config::AppExecutor::new(
            self.net.genesis(),
            sagittarius_crypto::Blake3Hasher,
            sagittarius_crypto::Ed25519Verifier,
        );
        for block in store
            .finalized_range(Height::new(1), Height::new(height))
            .unwrap()
            .unwrap()
        {
            exec.apply_committed(&block).unwrap();
        }
        exec
    }

    /// Node `i`'s finalized tip height.
    pub fn finalized_tip(&self, i: usize) -> u64 {
        let dir = DataDir::open(&self.dirs[i].0, self.net.context()).unwrap();
        let store = BlockDb::open(&dir.blocks_path(), self.net.block_validator()).unwrap();
        store.finalized_tip().unwrap().0.get()
    }

    /// The finalized block at `height` in node `i`'s store.
    pub fn finalized_at(&self, i: usize, height: u64) -> Option<BlockId> {
        let dir = DataDir::open(&self.dirs[i].0, self.net.context()).unwrap();
        let store = BlockDb::open(&dir.blocks_path(), self.net.block_validator()).unwrap();
        store.finalized_at(Height::new(height)).unwrap()
    }

    /// Like [`Cluster::replay`], starting from node `i`'s newest stored
    /// executor snapshot.
    pub fn replay_from_checkpoint(
        &self,
        i: usize,
        height: u64,
    ) -> sagittarius_config::AppExecutor<
        sagittarius_crypto::Blake3Hasher,
        sagittarius_crypto::Ed25519Verifier,
    > {
        use sagittarius_types::Executor;
        let dir = DataDir::open(&self.dirs[i].0, self.net.context()).unwrap();
        let store = BlockDb::open(&dir.blocks_path(), self.net.block_validator()).unwrap();
        let mut exec = sagittarius_config::AppExecutor::new(
            self.net.genesis(),
            sagittarius_crypto::Blake3Hasher,
            sagittarius_crypto::Ed25519Verifier,
        );
        let (at, bytes) = store.snapshots().unwrap().into_iter().next().unwrap();
        exec.restore(&sagittarius_types::ExecutorSnapshot::from_bytes(&bytes).unwrap())
            .unwrap();
        for block in store
            .finalized_range(at, Height::new(height))
            .unwrap()
            .unwrap()
        {
            exec.apply_committed(&block).unwrap();
        }
        exec
    }

    /// A node whose key (seed `seed`) is not in the genesis set, with its
    /// own directory and address (D-153).
    pub fn outsider(seed: u8, tag: &str) -> Outsider {
        Outsider {
            signer: Arc::new(sagittarius_testkit::signer(seed)),
            keys: NoiseKeys::generate().unwrap(),
            dir: TempDir::new(tag),
            addr: any_port(),
        }
    }

    /// The outsider's spec: it dials every validator; they have no address
    /// for it (D-170).
    pub fn outsider_spec(&self, o: &Outsider) -> NodeSpec {
        let mut spec = NodeSpec::new(
            Arc::new(self.net.genesis().clone()),
            Arc::clone(&o.signer),
            o.keys.clone(),
            o.dir.0.clone(),
            o.addr,
        );
        spec.peers = self.addrs.clone();
        spec.backoff = (Duration::from_millis(10), Duration::from_millis(200));
        spec.checkpoint_every = self.checkpoint_every;
        spec.snapshot_sync_gap = self.snapshot_sync_gap;
        spec
    }

    /// The heights with a stored state certificate under `data_dir`.
    pub fn certified_in(&self, data_dir: &std::path::Path) -> Vec<u64> {
        let dir = DataDir::open(data_dir, self.net.context()).unwrap();
        let store = BlockDb::open(&dir.blocks_path(), self.net.block_validator()).unwrap();
        let (tip, _) = store.finalized_tip().unwrap();
        (1..=tip.get())
            .filter(|h| store.state_cert(Height::new(*h)).unwrap().is_some())
            .collect()
    }

    /// The finalized block IDs in node `i`'s store, from height 1.
    pub fn finalized(&self, i: usize) -> Vec<BlockId> {
        self.finalized_in(&self.dirs[i].0)
    }

    /// Node `i`'s finalized blocks from height 1, as (round, the view its
    /// parent certificate certifies, proposer).
    pub fn rounds(&self, i: usize) -> Vec<(u64, u64, sagittarius_types::ValidatorId)> {
        let dir = DataDir::open(&self.dirs[i].0, self.net.context()).unwrap();
        let store = BlockDb::open(&dir.blocks_path(), self.net.block_validator()).unwrap();
        let (tip, _) = store.finalized_tip().unwrap();
        (1..=tip.get())
            .map(|h| {
                let id = store.finalized_at(Height::new(h)).unwrap().unwrap();
                let block = store.get(&id).unwrap().unwrap();
                let header = block.header();
                (
                    header.round.get(),
                    header.justify.view().get(),
                    header.proposer,
                )
            })
            .collect()
    }

    /// D-206: forgets the certificates at `height` (and, at a boundary,
    /// its epoch's link) in the stopped node's store under `data_dir`.
    pub fn forget_certificates_in(&self, data_dir: &std::path::Path, height: u64) {
        let dir = DataDir::open(data_dir, self.net.context()).unwrap();
        let mut store = BlockDb::open(&dir.blocks_path(), self.net.block_validator()).unwrap();
        store.forget_certificates_at(Height::new(height)).unwrap();
        assert!(
            store
                .epoch_link(EpochNumber::new(height / 1_000 - 1))
                .unwrap()
                .is_none()
        );
    }

    /// The finalized block IDs in the store under `data_dir`.
    pub fn finalized_in(&self, data_dir: &std::path::Path) -> Vec<BlockId> {
        let dir = DataDir::open(data_dir, self.net.context()).unwrap();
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

/// A node outside the genesis set.
pub struct Outsider {
    pub signer: Arc<sagittarius_crypto::Ed25519Signer>,
    pub keys: NoiseKeys,
    pub dir: TempDir,
    pub addr: SocketAddr,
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
