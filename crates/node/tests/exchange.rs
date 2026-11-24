//! E5.3 end to end (D-123, D-124): orders submitted over HTTP to different
//! validators match once, every node reports the fills in JSON, every
//! node's store replays to the same book, and a restarted node agrees.

mod common;

use std::net::SocketAddr;

use common::{Cluster, WAIT, reach};
use sagittarius_crypto::{Blake3Hasher, Ed25519Signer};
use sagittarius_node::NodeHandle;
use sagittarius_node::api::hex;
use sagittarius_orderbook::{
    Action, Body, DEVNET_BTC, DEVNET_MARKET, DEVNET_USDC, ExchangeGenesis, Side, Tif,
};
use sagittarius_testkit::signer;
use sagittarius_types::{Encode, Executor, Transaction, account_id};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const FUNDS: u64 = 1_000_000_000;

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

async fn submit(node: &NodeHandle, tx: &[u8]) -> String {
    let body = format!("{{\"tx\": \"{}\"}}", hex(tx));
    let (code, json) = http(node.api_addr.unwrap(), "POST", "/tx", Some(&body)).await;
    assert_eq!(code, 200, "{json}");
    json["id"].as_str().unwrap().to_owned()
}

fn order(
    cluster: &Cluster,
    who: &Ed25519Signer,
    nonce: u64,
    side: Side,
    price: u64,
    tif: Tif,
) -> Vec<u8> {
    let body = Body::new(vec![Action::Place {
        market: DEVNET_MARKET,
        side,
        price,
        size: 1,
        tif,
    }])
    .to_canonical_bytes();
    Transaction::sign(who, cluster.net.context(), nonce, body).to_canonical_bytes()
}

async fn committed(node: &NodeHandle, id: &str) -> Value {
    for _ in 0..200 {
        let (code, json) = http(node.api_addr.unwrap(), "GET", &format!("/tx/{id}"), None).await;
        if code == 200 && json["status"] == "committed" {
            return json;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("{id} did not commit");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn orders_match_once_and_every_node_holds_the_same_book() {
    let (alice, bob) = (signer(110), signer(111));
    let funded = [&alice, &bob].map(|s| account_id(&Blake3Hasher, &s.public_key()));
    let mut cluster = Cluster::exchange(4, "exch", ExchangeGenesis::devnet(funded, FUNDS, None));
    // Checkpoints every 5 blocks, so the restart below restores one (D-100).
    cluster.checkpoint_every = 10;
    assert_eq!(cluster.net.context().protocol_version(), 1);
    let mut nodes = Vec::new();
    for i in 0..4 {
        nodes.push(cluster.start(i).await);
    }
    reach(&mut nodes[0], 2).await;

    // Alice rests three asks through node 0; bob takes two through node 1.
    let mut asks = Vec::new();
    for n in 0..3 {
        asks.push(
            submit(
                &nodes[0],
                &order(&cluster, &alice, n, Side::Ask, 6_500_000 + n, Tif::Gtc),
            )
            .await,
        );
    }
    for id in &asks {
        committed(&nodes[0], id).await;
    }
    let take = submit(
        &nodes[1],
        &order(&cluster, &bob, 0, Side::Bid, 6_500_001, Tif::Ioc),
    )
    .await;
    let take2 = submit(
        &nodes[1],
        &order(&cluster, &bob, 1, Side::Bid, 6_500_001, Tif::Ioc),
    )
    .await;

    // Every node reports the same decoded receipt.
    let mut seen = Vec::new();
    for node in &nodes {
        let json = committed(node, &take).await;
        let receipt = &json["receipt"];
        assert_eq!(receipt["kind"], "applied", "{json}");
        let action = &receipt["actions"][0];
        assert_eq!(action["result"], "placed", "{json}");
        assert_eq!(action["filled"], 1);
        assert_eq!(action["fills"][0]["price"], 6_500_000);
        assert_eq!(
            action["fills"][0]["maker"],
            hex(funded[0].as_bytes()),
            "alice's oldest, best ask"
        );
        assert_eq!(action["fills"][0]["taker_fee"], 20);
        seen.push(json["receipt"]["bytes"].clone());
    }
    assert!(seen.windows(2).all(|w| w[0] == w[1]));
    let json = committed(&nodes[2], &take2).await;
    assert_eq!(
        json["receipt"]["actions"][0]["fills"][0]["price"],
        6_500_001
    );

    // Node 3 restarts from its data directory and catches up.
    let height = nodes[0].status().committed.get();
    nodes.pop().unwrap().stop().await.unwrap();
    let mut back = cluster.start(3).await;
    let restarted = back.wait_for(WAIT, |s| s.started).await.expect("started");
    assert!(restarted.checkpoint > 0, "{restarted:?}");
    assert_eq!(restarted.checkpoint % 10, 0);
    assert!(restarted.replayed < 12, "{restarted:?}");
    reach(&mut back, height + 3).await;
    nodes.push(back);
    let tip = nodes
        .iter()
        .map(|n| n.status().committed.get())
        .min()
        .unwrap();
    for node in nodes {
        node.stop().await.unwrap();
    }

    // Every store replays to the same root and book at a common height.
    let replays: Vec<_> = (0..4).map(|i| cluster.replay(i, tip)).collect();
    let root = replays[0].last_result().unwrap().state_root;
    for exec in &replays {
        assert_eq!(exec.applied_height().get(), tip);
        assert_eq!(exec.last_result().unwrap().state_root, root);
        let book = exec.exchange().unwrap();
        book.audit().unwrap();
        assert_eq!(book.to_bytes(), replays[0].exchange().unwrap().to_bytes());
    }
    let book = replays[0].exchange().unwrap();
    assert_eq!(book.depth(DEVNET_MARKET, Side::Ask), vec![(6_500_002, 1)]);
    // Bob paid 6,500,000 + 6,500,001 for 2 lots, less nothing: fees come
    // out of what he receives.
    assert_eq!(
        book.balance(&funded[1], DEVNET_USDC).available,
        FUNDS - 13_000_001
    );
    assert_eq!(
        book.balance(&funded[1], DEVNET_BTC).available,
        FUNDS + 2 * (10_000 - 20)
    );
}

fn unix_ms() -> u64 {
    u64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis(),
    )
    .unwrap()
}

/// E6.2: on a version 2 chain every block carries its proposer's time
/// (D-138); `/tx` and the fills in `/trades` report it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_2_exchange_reports_block_times() {
    let started = unix_ms();
    let (alice, bob) = (signer(120), signer(121));
    let funded = [&alice, &bob].map(|s| account_id(&Blake3Hasher, &s.public_key()));
    let cluster = Cluster::exchange_v2(4, "exv2", ExchangeGenesis::devnet(funded, FUNDS, None));
    assert_eq!(cluster.net.context().protocol_version(), 2);
    let mut nodes = Vec::new();
    for i in 0..4 {
        nodes.push(cluster.start(i).await);
    }
    reach(&mut nodes[0], 2).await;
    let ask = submit(
        &nodes[0],
        &order(&cluster, &alice, 0, Side::Ask, 6_500_000, Tif::Gtc),
    )
    .await;
    let ask = committed(&nodes[0], &ask).await;
    let take = submit(
        &nodes[1],
        &order(&cluster, &bob, 0, Side::Bid, 6_500_000, Tif::Ioc),
    )
    .await;
    let take = committed(&nodes[2], &take).await;
    assert_eq!(take["receipt"]["actions"][0]["filled"], 1, "{take}");
    let ask_time = ask["time"].as_u64().expect("a version 2 block time");
    let take_time = take["time"].as_u64().expect("a version 2 block time");
    assert!(started <= ask_time && ask_time < take_time, "{ask} {take}");
    assert!(take_time <= unix_ms() + 500);
    // Node 3 reports the fill once it has executed the taker's block.
    committed(&nodes[3], take["id"].as_str().unwrap()).await;
    let (code, trades) = http(nodes[3].api_addr.unwrap(), "GET", "/trades/0", None).await;
    assert_eq!(code, 200, "{trades}");
    let fill = &trades["trades"][0];
    assert_eq!(fill["time"].as_u64(), Some(take_time), "{trades}");
    // Every node agrees on the block and its time.
    for node in &nodes {
        let json = committed(node, take["id"].as_str().unwrap()).await;
        assert_eq!(json["time"], take["time"]);
        assert_eq!(json["height"], take["height"]);
    }
    for node in nodes {
        node.stop().await.unwrap();
    }
}

/// E8.2 (D-204): a validator killed mid-load (its task aborted, so only what
/// storage acknowledged survives) restarts from its newest checkpoint,
/// replays, keeps executing live blocks, and reports the same commitment
/// version 2 root as its peers; every store replays to that root, which
/// equals a tree built from scratch.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_validator_killed_mid_load_rebuilds_the_same_tree() {
    let (alice, bob) = (signer(120), signer(121));
    let funded = [&alice, &bob].map(|s| account_id(&Blake3Hasher, &s.public_key()));
    let mut cluster = Cluster::exchange(4, "tree", ExchangeGenesis::devnet(funded, FUNDS, None));
    cluster.checkpoint_every = 10;
    let mut nodes = Vec::new();
    for i in 0..4 {
        nodes.push(cluster.start(i).await);
    }
    reach(&mut nodes[0], 2).await;

    // Alice rests asks through node 0, bob takes some through node 1.
    let mut nonce = (0u64, 0u64);
    let mut load = async |nodes: &[NodeHandle], rounds: u64| -> Vec<String> {
        let mut ids = Vec::new();
        for _ in 0..rounds {
            let ask = order(
                &cluster,
                &alice,
                nonce.0,
                Side::Ask,
                6_500_000 + nonce.0 % 5,
                Tif::Gtc,
            );
            ids.push(submit(&nodes[0], &ask).await);
            nonce.0 += 1;
            let bid = order(&cluster, &bob, nonce.1, Side::Bid, 6_500_002, Tif::Ioc);
            ids.push(submit(&nodes[1], &bid).await);
            nonce.1 += 1;
        }
        ids
    };
    let first = load(&nodes, 8).await;
    committed(&nodes[0], &first[first.len() / 2]).await;
    // Killed after its first checkpoint, so the restart restores one.
    nodes[3]
        .wait_for(WAIT, |s| s.checkpoints_written >= 1)
        .await
        .unwrap_or_else(|s| panic!("no checkpoint: {s:?}"));
    nodes.pop().unwrap().kill().await;
    let during = load(&nodes, 12).await;
    committed(&nodes[0], during.last().unwrap()).await;

    let height = nodes[0].status().committed.get();
    let mut back = cluster.start(3).await;
    let restarted = back.wait_for(WAIT, |s| s.started).await.expect("started");
    assert!(restarted.checkpoint > 0, "{restarted:?}");
    reach(&mut back, height + 2).await;
    nodes.push(back);
    // Live blocks after the restart, checked on the restarted node itself.
    let after = load(&nodes, 6).await;
    let last = committed(&nodes[3], after.last().unwrap()).await;
    let last_height = last["height"].as_u64().unwrap();

    // With no more transactions, every node's tree stops changing: equal
    // roots once each has applied the last one.
    let mut roots = Vec::new();
    for node in &mut nodes {
        let s = node
            .wait_for(WAIT, |s| s.applied.get() >= last_height + 2)
            .await
            .expect("applied the load");
        roots.push(s.tree_root.expect("the exchange keeps a tree"));
    }
    assert!(roots.windows(2).all(|w| w[0] == w[1]), "{roots:?}");
    let tip = nodes
        .iter()
        .map(|n| n.status().committed.get())
        .min()
        .unwrap();
    for node in nodes {
        node.stop().await.unwrap();
    }
    for i in 0..4 {
        for exec in [
            cluster.replay(i, tip),
            cluster.replay_from_checkpoint(i, tip),
        ] {
            let book = exec.exchange().unwrap();
            assert_eq!(book.tree().root(), roots[0]);
            assert_eq!(book.tree(), &book.recompute_tree(&Blake3Hasher));
        }
    }
    let book = cluster.replay(0, tip);
    let book = book.exchange().unwrap();
    assert!(book.tree().len() > 4, "orders rest and balances moved");
    assert_eq!(book.nonce(&funded[0]), 26);
}
