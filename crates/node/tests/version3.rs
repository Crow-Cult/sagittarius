//! E8.3 end to end (D-203): on protocol version 3 validators certify the
//! state tree's root beside the `LtHash16` root at every certified height;
//! nodes store and serve both certificates, keep them across a restart, and
//! a validator far behind syncs from a checkpoint that carries both.

mod common;

use std::net::SocketAddr;

use common::{Cluster, WAIT, reach};
use sagittarius_crypto::{Blake3Hasher, Ed25519Verifier};
use sagittarius_node::NodeHandle;
use sagittarius_node::api::{hex, unhex};
use sagittarius_orderbook::{Action, Body, DEVNET_MARKET, ExchangeGenesis, Side, Tif};
use sagittarius_testkit::signer;
use sagittarius_types::{
    COMMITMENT_LTHASH, COMMITMENT_TREE, Encode, StateCertificate, Transaction, account_id,
    decode_exact_with,
};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

async fn http(addr: SocketAddr, path: &str, body: Option<&str>) -> (u16, Value) {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let method = if body.is_some() { "POST" } else { "GET" };
    let body = body.unwrap_or("");
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).await.unwrap();
    let code = response[9..12].parse().unwrap();
    let json = response
        .split_once("\r\n\r\n")
        .and_then(|(_, b)| serde_json::from_str(b).ok())
        .unwrap_or(Value::Null);
    (code, json)
}

fn cluster(tag: &str) -> Cluster {
    let funded = [account_id(&Blake3Hasher, &signer(130).public_key())];
    Cluster::exchange_v3(4, tag, ExchangeGenesis::devnet(funded, 1 << 40, None))
}

async fn submit_orders(cluster: &Cluster, node: &NodeHandle, nonces: std::ops::Range<u64>) {
    for nonce in nonces {
        let body = Body::new(vec![Action::Place {
            market: DEVNET_MARKET,
            side: if nonce % 2 == 0 { Side::Bid } else { Side::Ask },
            price: 6_500_000 + nonce % 7,
            size: 1,
            tif: Tif::Gtc,
        }])
        .to_canonical_bytes();
        let tx = Transaction::sign(&signer(130), cluster.net.context(), nonce, body);
        let body = format!("{{\"tx\": \"{}\"}}", hex(&tx.to_canonical_bytes()));
        let (code, json) = http(node.api_addr.unwrap(), "/tx", Some(&body)).await;
        assert_eq!(code, 200, "{json}");
    }
}

/// The certificate a node serves at `height` under `commitment`, verified.
async fn served(
    cluster: &Cluster,
    node: &NodeHandle,
    height: u64,
    commitment: u8,
) -> StateCertificate {
    let (code, json) = http(
        node.api_addr.unwrap(),
        &format!("/certificate/{height}?commitment={commitment}"),
        None,
    )
    .await;
    assert_eq!(code, 200, "{json}");
    assert_eq!(json["commitment"], commitment);
    let bytes = unhex(json["bytes"].as_str().unwrap()).unwrap();
    let cert: StateCertificate = decode_exact_with(&bytes, &cluster.net.wire()).unwrap();
    cluster
        .net
        .genesis()
        .cert_verifier(&Ed25519Verifier)
        .verify_state_cert(&cert)
        .unwrap();
    cert
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn version_3_certifies_and_serves_both_roots() {
    let cluster = cluster("v3cert");
    assert_eq!(cluster.net.context().protocol_version(), 3);
    let mut nodes = Vec::new();
    for i in 0..4 {
        nodes.push(cluster.start(i).await);
    }
    reach(&mut nodes[0], 2).await;
    submit_orders(&cluster, &nodes[0], 0..10).await;
    for node in &mut nodes {
        node.wait_for(WAIT, |s| s.certified >= 40 && s.tree_certified >= 40)
            .await
            .unwrap_or_else(|s| panic!("{s:?}"));
    }
    let (_, status) = http(nodes[1].api_addr.unwrap(), "/status", None).await;
    assert!(status["tree_certified"].as_u64().unwrap() >= 40, "{status}");
    assert!(status["tree_certs"].as_u64().unwrap() >= 4, "{status}");
    let (code, _) = http(
        nodes[0].api_addr.unwrap(),
        "/certificate/30?commitment=3",
        None,
    )
    .await;
    assert_eq!(code, 400);

    let mut trees = Vec::new();
    for node in &nodes {
        let lthash = served(&cluster, node, 30, COMMITMENT_LTHASH).await;
        let tree = served(&cluster, node, 30, COMMITMENT_TREE).await;
        assert_eq!(tree.claim.block_id, lthash.claim.block_id);
        assert_eq!(tree.claim.height, lthash.claim.height);
        trees.push(tree.claim);
    }
    assert!(trees.windows(2).all(|w| w[0] == w[1]), "{trees:?}");

    // A restarted node keeps both, and serves them from its store.
    let restarted = nodes.pop().unwrap();
    restarted.stop().await.unwrap();
    let mut back = cluster.start(3).await;
    let started = back.wait_for(WAIT, |s| s.started).await.expect("started");
    assert!(started.tree_certified >= 40, "{started:?}");
    assert_eq!(
        served(&cluster, &back, 30, COMMITMENT_TREE).await.claim,
        trees[0]
    );
    nodes.push(back);
    for node in nodes {
        node.stop().await.unwrap();
    }
    // The certified tree root is the root every store replays to.
    let exec = cluster.replay(1, 30);
    assert_eq!(exec.exchange().unwrap().tree().root(), trees[0].state_root);
    assert!(exec.exchange().unwrap().tree().len() > 3, "orders rest");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_validator_far_behind_syncs_a_checkpoint_with_both_certificates() {
    let mut cluster = cluster("v3ckpt");
    cluster.checkpoint_every = 50;
    cluster.snapshot_sync_gap = 50;
    let mut nodes = Vec::new();
    for i in 0..4 {
        nodes.push(cluster.start(i).await);
    }
    reach(&mut nodes[0], 5).await;
    submit_orders(&cluster, &nodes[0], 0..10).await;
    reach(&mut nodes[3], 15).await;
    let down_at = nodes[3].status().committed.get();
    nodes.pop().unwrap().stop().await.unwrap();
    submit_orders(&cluster, &nodes[0], 10..20).await;
    for node in &mut nodes {
        node.wait_for(WAIT, |s| {
            s.committed.get() >= down_at + 170 && s.tree_certified >= down_at + 160
        })
        .await
        .unwrap_or_else(|s| panic!("{s:?}"));
    }

    let mut back = cluster.start(3).await;
    let started = back.wait_for(WAIT, |s| s.started).await.expect("started");
    assert!(started.synced_from > down_at + 50, "{started:?}");
    let synced_from = started.synced_from;
    // Both certificates came with the checkpoint and are served.
    let tree = served(&cluster, &back, synced_from, COMMITMENT_TREE).await;
    let lthash = served(&cluster, &back, synced_from, COMMITMENT_LTHASH).await;
    assert_eq!(tree.claim.block_id, lthash.claim.block_id);
    let target = nodes[0].status().committed.get() + 20;
    reach(&mut back, target).await;
    // Its own tree roots after the sync match the others' certificates, or
    // it would have stopped.
    let certified = back
        .wait_for(WAIT, |s| s.tree_certs >= 2)
        .await
        .unwrap_or_else(|s| panic!("{s:?}"));
    assert!(!certified.halted);
    nodes.push(back);
    for node in nodes {
        node.stop().await.unwrap();
    }
    let tip = (0..4).map(|i| cluster.finalized_tip(i)).min().unwrap();
    let a = cluster.replay_from_checkpoint(3, tip);
    let b = cluster.replay(0, tip);
    assert_eq!(
        a.exchange().unwrap().tree().root(),
        b.exchange().unwrap().tree().root()
    );
    assert_eq!(
        cluster
            .replay(0, synced_from)
            .exchange()
            .unwrap()
            .tree()
            .root(),
        tree.claim.state_root
    );
}

/// D-203 at the node: a node whose own tree root differs from a valid
/// commitment 2 certificate stops, though commitment 1 agrees. A relay hands
/// a follower committed ranges (D-177) in which every commitment 2
/// certificate is replaced by one the genesis validators signed over another
/// root (the test holds their keys) and commitment 1's pass untouched.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[allow(clippy::too_many_lines)]
async fn a_follower_whose_tree_root_differs_from_a_certificate_stops() {
    use sagittarius_types::{ConsensusMsg, Digest, EpochNumber, StateVote, ValidatorIdScheme};
    let cluster = cluster("v3diverge");
    let mut nodes = Vec::new();
    for i in 0..4 {
        nodes.push(cluster.start(i).await);
    }
    reach(&mut nodes[0], 2).await;
    submit_orders(&cluster, &nodes[0], 0..6).await;
    for node in &mut nodes {
        reach(node, 30).await;
    }
    let relay = signer(98);
    let keys = sagittarius_network::NoiseKeys::generate().unwrap();
    let local = sagittarius_network::Local {
        context: *cluster.net.context(),
        keys: keys.clone(),
        identity: sagittarius_network::Identity::sign(&relay, cluster.net.context(), &keys.public),
        limits: sagittarius_network::FrameLimits::new(cluster.net.wire()),
    };
    let relay_id = sagittarius_crypto::Blake3IdScheme.validator_id(&relay.public_key());
    let relay_addr = common::any_port();
    let mut config = sagittarius_network::Config::new(relay_id, relay_addr);
    let zero = cluster.net.id(0);
    config.peers.insert(zero, cluster.addrs[&zero]);
    let (bare, mut inbox) = sagittarius_network::Transport::start(local, config)
        .await
        .unwrap();
    let outsider = Cluster::outsider(99, "v3diverge-follower");
    let follower_id =
        sagittarius_crypto::Blake3IdScheme.validator_id(&outsider.signer.public_key());
    let mut spec = cluster.outsider_spec(&outsider);
    spec.peers = std::iter::once((relay_id, relay_addr)).collect();
    let mut follower = sagittarius_node::start(spec)
        .await
        .expect("the follower starts");
    let net = &cluster.net;
    let certs = net.cert_verifier();
    let (mut replaced, mut passed) = (0u64, 0u64);
    let relaying = async {
        while let Some(inbound) = inbox.recv().await {
            match inbound.msg {
                ConsensusMsg::SyncRequest(request) if inbound.from == follower_id => {
                    let _ = bare.send(&zero, &ConsensusMsg::SyncRequest(request));
                }
                ConsensusMsg::SyncResponse(mut response) if inbound.from == zero => {
                    for cert in &mut response.certificates {
                        assert_eq!(cert.epoch, EpochNumber::ZERO);
                        if cert.claim.commitment != COMMITMENT_TREE {
                            passed += 1;
                            continue;
                        }
                        let mut claim = cert.claim;
                        claim.state_root = Digest::new([7; 32]);
                        let votes: Vec<_> = (0..net.len())
                            .map(|i| {
                                certs
                                    .verify_state_vote(&StateVote::sign(
                                        net.signer(i),
                                        *net.context(),
                                        cert.epoch,
                                        claim,
                                        net.id(i),
                                    ))
                                    .unwrap()
                            })
                            .collect();
                        *cert = certs.assemble_state_cert(&votes).unwrap().cert().clone();
                        replaced += 1;
                    }
                    let _ = bare.send(&follower_id, &ConsensusMsg::SyncResponse(response));
                }
                _ => {}
            }
        }
    };
    tokio::select! {
        () = relaying => panic!("the relay's transport closed"),
        stopped = tokio::time::timeout(WAIT, follower.closed()) => {
            stopped.expect("the follower stops on its own");
        }
    }
    let s = follower.status();
    assert!(s.halted, "{s:?}");
    assert!(replaced > 0, "ranges carried commitment 2 certificates");
    assert!(passed > 0, "and commitment 1's");
    let why = follower.stop().await.expect_err("it stopped on an error");
    assert!(
        why.to_string().contains("under commitment 2 differs"),
        "{why}"
    );
    let target = nodes[0].status().committed.get() + 10;
    for node in &mut nodes {
        let s = reach(node, target).await;
        assert!(!s.halted, "{s:?}");
    }
    for node in nodes {
        node.stop().await.unwrap();
    }
}
