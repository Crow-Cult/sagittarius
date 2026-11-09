//! E5.4 end to end: validators certify their state roots every ten heights
//! (D-127, D-128), every node stores the same certificates, and a validator
//! far behind restarts from a peer's certified checkpoint (D-130).

mod common;

use std::net::SocketAddr;

use common::{Cluster, WAIT, reach};
use sagittarius_crypto::{Blake3Hasher, Ed25519Verifier};
use sagittarius_node::NodeHandle;
use sagittarius_node::api::{hex, unhex};
use sagittarius_orderbook::{Action, Body, DEVNET_MARKET, ExchangeGenesis, Side, Tif};
use sagittarius_testkit::signer;
use sagittarius_types::{
    DecodeLimits, Encode, StateCertificate, Transaction, account_id, decode_exact,
};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

async fn http(addr: SocketAddr, method: &str, path: &str, body: Option<&str>) -> (u16, Value) {
    let mut stream = TcpStream::connect(addr).await.unwrap();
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

fn exchange_cluster(tag: &str) -> Cluster {
    let funded = [account_id(&Blake3Hasher, &signer(120).public_key())];
    Cluster::exchange(4, tag, ExchangeGenesis::devnet(funded, 1 << 40, None))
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
        let tx = Transaction::sign(&signer(120), cluster.net.context(), nonce, body);
        let body = format!("{{\"tx\": \"{}\"}}", hex(&tx.to_canonical_bytes()));
        let (code, json) = http(node.api_addr.unwrap(), "POST", "/tx", Some(&body)).await;
        assert_eq!(code, 200, "{json}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_node_stores_the_same_certificates_of_its_own_roots() {
    let cluster = exchange_cluster("cert");
    let mut nodes = Vec::new();
    for i in 0..4 {
        nodes.push(cluster.start(i).await);
    }
    reach(&mut nodes[0], 2).await;
    submit_orders(&cluster, &nodes[0], 0..10).await;
    for node in &mut nodes {
        node.wait_for(WAIT, |s| s.certified >= 40)
            .await
            .unwrap_or_else(|s| panic!("{s:?}"));
    }
    let (code, status) = http(nodes[1].api_addr.unwrap(), "GET", "/status", None).await;
    assert_eq!(code, 200);
    assert!(status["certified"].as_u64().unwrap() >= 40, "{status}");
    let (code, json) = http(nodes[0].api_addr.unwrap(), "GET", "/certificate/15", None).await;
    assert_eq!(code, 404, "{json}");

    let certs = cluster.net.genesis().cert_verifier(&Ed25519Verifier);
    let mut seen = Vec::new();
    for node in &nodes {
        let (code, json) = http(node.api_addr.unwrap(), "GET", "/certificate/30", None).await;
        assert_eq!(code, 200, "{json}");
        let bytes = unhex(json["bytes"].as_str().unwrap()).unwrap();
        let cert: StateCertificate = decode_exact(&bytes, DecodeLimits::new(0, 0)).unwrap();
        let verified = certs.verify_state_cert(&cert).unwrap();
        assert!(json["signers"].as_array().unwrap().len() >= 3);
        seen.push(*verified.claim());
    }
    // Certificates may hold different signer sets, but one claim.
    assert!(seen.windows(2).all(|w| w[0] == w[1]), "{seen:?}");
    for node in nodes {
        node.stop().await.unwrap();
    }
    // The certified root is the root every store replays to.
    let exec = cluster.replay(2, 30);
    assert_eq!(exec.last_result().unwrap().state_root, seen[0].state_root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_validator_far_behind_restarts_from_a_certified_checkpoint() {
    let mut cluster = exchange_cluster("ckpt");
    cluster.checkpoint_every = 50;
    cluster.snapshot_sync_gap = 50;
    let mut nodes = Vec::new();
    for i in 0..4 {
        nodes.push(cluster.start(i).await);
    }
    reach(&mut nodes[0], 5).await;
    submit_orders(&cluster, &nodes[0], 0..10).await;
    reach(&mut nodes[3], 15).await;

    // Node 3 stops; the others go on past two more checkpoints.
    let down_at = nodes[3].status().committed.get();
    nodes.pop().unwrap().stop().await.unwrap();
    submit_orders(&cluster, &nodes[0], 10..20).await;
    for node in &mut nodes {
        node.wait_for(WAIT, |s| {
            s.committed.get() >= down_at + 170 && s.certified >= down_at + 160
        })
        .await
        .unwrap_or_else(|s| panic!("{s:?}"));
    }

    let mut back = cluster.start(3).await;
    let started = back.wait_for(WAIT, |s| s.started).await.expect("started");
    assert!(started.synced_from > down_at + 50, "{started:?}");
    assert_eq!(started.synced_from % 50, 0);
    assert_eq!(started.checkpoint, started.synced_from, "{started:?}");
    assert!(started.replayed < 64, "{started:?}");
    let target = nodes[0].status().committed.get() + 20;
    reach(&mut back, target).await;
    // Its own roots after the sync match the others' certificates, or it
    // would have stopped.
    let certified = back
        .wait_for(WAIT, |s| s.state_certs >= 2)
        .await
        .unwrap_or_else(|s| panic!("{s:?}"));
    assert!(!certified.halted);
    let synced_from = started.synced_from;
    nodes.push(back);
    for node in nodes {
        node.stop().await.unwrap();
    }
    // Its store holds only the new base and later blocks.
    assert!(cluster.finalized_at(3, 1).is_none());
    assert!(cluster.finalized_at(3, synced_from).is_some());
    let tip = (0..4).map(|i| cluster.finalized_tip(i)).min().unwrap();
    let a = cluster.replay_from_checkpoint(3, tip);
    let b = cluster.replay(0, tip);
    assert_eq!(
        a.last_result().unwrap().state_root,
        b.last_result().unwrap().state_root
    );
    assert_eq!(
        a.exchange().unwrap().to_bytes(),
        b.exchange().unwrap().to_bytes()
    );
}
