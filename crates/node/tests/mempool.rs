//! E4.4 end to end: transactions submitted over HTTP to one validator are
//! gossiped (D-87), proposed from the mempool (D-86), executed by every
//! node exactly once, and reported by the endpoint (D-88).

mod common;

use std::net::SocketAddr;

use common::{Cluster, WAIT, reach};
use sagittarius_execution::{Body, Op};
use sagittarius_node::NodeHandle;
use sagittarius_node::api::hex;
use sagittarius_testkit::signer;
use sagittarius_types::{Encode, Transaction};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// One HTTP/1.1 exchange: status code and JSON body.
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

/// Client `seed`'s transaction `nonce`, putting `key = value`.
fn put(cluster: &Cluster, seed: u8, nonce: u64) -> Vec<u8> {
    let body = Body::new(vec![Op::Put {
        key: format!("k{nonce}").into_bytes(),
        value: vec![seed; 8],
    }])
    .to_canonical_bytes();
    Transaction::sign(&signer(seed), cluster.net.context(), nonce, body).to_canonical_bytes()
}

async fn submit(node: &NodeHandle, tx: &[u8]) -> (u16, Value) {
    let body = format!("{{\"tx\": \"{}\"}}", hex(tx));
    http(node.api_addr.unwrap(), "POST", "/tx", Some(&body)).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn submitted_transactions_commit_once_on_every_node() {
    let cluster = Cluster::new(4, "txs");
    let mut nodes = Vec::new();
    for i in 0..4 {
        nodes.push(cluster.start(i).await);
    }
    reach(&mut nodes[0], 2).await;
    // Five clients, eight transactions each, all sent to node 0 in nonce
    // order but interleaved across clients.
    let mut ids = Vec::new();
    for nonce in 0..8 {
        for seed in 100..105 {
            let (code, json) = submit(&nodes[0], &put(&cluster, seed, nonce)).await;
            assert_eq!(code, 200, "{json}");
            assert_eq!(json["status"], "admitted");
            ids.push(json["id"].as_str().unwrap().to_owned());
        }
    }
    let total = ids.len() as u64;
    // Every node executes each transaction exactly once.
    for node in &mut nodes {
        let s = node
            .wait_for(WAIT, |s| s.txs_committed >= total)
            .await
            .unwrap_or_else(|s| panic!("{s:?}"));
        assert_eq!(s.txs_committed, total, "no transaction executes twice");
    }
    // Gossip carried them: another node admitted them from node 0.
    assert!(nodes[2].status().txs_gossiped_in > 0);
    // Any node reports any of them committed and applied.
    for (i, id) in ids.iter().enumerate() {
        let node = &nodes[i % 4];
        let (code, json) = http(node.api_addr.unwrap(), "GET", &format!("/tx/{id}"), None).await;
        assert_eq!(code, 200, "{json}");
        assert_eq!(json["status"], "committed");
        assert_eq!(json["receipt"]["kind"], "applied", "{json}");
    }
    // The pools drain.
    for node in &mut nodes {
        node.wait_for(WAIT, |s| s.mempool_txs == 0)
            .await
            .unwrap_or_else(|s| panic!("{s:?}"));
    }
    for node in nodes {
        node.stop().await.unwrap();
    }
    let chains: Vec<_> = (0..4).map(|i| cluster.finalized(i)).collect();
    common::assert_one_chain(&chains);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_endpoint_reports_rejections_duplicates_and_unknowns() {
    let cluster = Cluster::new(4, "api");
    let mut nodes = Vec::new();
    for i in 0..4 {
        nodes.push(cluster.start(i).await);
    }
    let api = nodes[1].api_addr.unwrap();
    assert!(api.ip().is_loopback(), "localhost by default");
    let (code, json) = http(api, "POST", "/tx", Some("{\"tx\": \"zz\"}")).await;
    assert_eq!(code, 400, "{json}");
    let (code, _) = http(api, "POST", "/tx", Some("not json")).await;
    assert!(code >= 400);

    let tx = put(&cluster, 100, 0);
    let (code, json) = submit(&nodes[1], &tx).await;
    assert_eq!((code, json["status"].as_str()), (200, Some("admitted")));
    let id = json["id"].as_str().unwrap().to_owned();
    let (code, json) = submit(&nodes[1], &tx).await;
    assert_eq!((code, json["status"].as_str()), (200, Some("known")));

    let mut forged = Transaction::decode_entry(&tx, cluster.net.genesis().limits()).unwrap();
    forged.nonce = 1;
    let (code, json) = submit(&nodes[1], &forged.to_canonical_bytes()).await;
    assert_eq!(code, 400);
    assert_eq!(json["error"], "bad signature");
    let (code, json) = submit(&nodes[1], &put(&cluster, 100, 64)).await;
    assert_eq!(code, 400);
    assert!(
        json["error"].as_str().unwrap().contains("too far ahead"),
        "{json}"
    );

    // Once committed, the same nonce is stale.
    nodes[1]
        .wait_for(WAIT, |s| s.txs_committed >= 1)
        .await
        .unwrap();
    let (code, json) = http(api, "GET", &format!("/tx/{id}"), None).await;
    assert_eq!((code, json["status"].as_str()), (200, Some("committed")));
    let mut other = put(&cluster, 100, 0);
    other.push(0);
    let (code, _) = submit(&nodes[1], &other).await;
    assert_eq!(code, 400, "trailing bytes are malformed");
    let replay = Transaction::sign(
        &signer(100),
        cluster.net.context(),
        0,
        b"different".to_vec(),
    )
    .to_canonical_bytes();
    let (code, json) = submit(&nodes[1], &replay).await;
    assert_eq!(code, 400);
    assert!(json["error"].as_str().unwrap().contains("stale"), "{json}");

    let (code, json) = http(api, "GET", &format!("/tx/{}", "ab".repeat(32)), None).await;
    assert_eq!((code, json["status"].as_str()), (404, Some("unknown")));
    let (code, _) = http(api, "GET", "/tx/xyz", None).await;
    assert_eq!(code, 400);
    let (code, json) = http(api, "GET", "/status", None).await;
    assert_eq!(code, 200);
    assert!(json["committed"].as_u64().unwrap() >= 1, "{json}");
    assert!(json["mempool"]["txs"].is_u64());
    for node in nodes {
        node.stop().await.unwrap();
    }
}
