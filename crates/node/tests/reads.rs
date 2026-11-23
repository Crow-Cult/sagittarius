//! E5.5 end to end (D-131 to D-134): any node answers order-book reads the
//! same way, trades are polled by cursor, a restarted node rebuilds its
//! recent fills by replay, and a key-value chain answers 404.

mod common;

use std::net::SocketAddr;

use common::{Cluster, WAIT, reach};
use sagittarius_crypto::{Blake3Hasher, Ed25519Signer};
use sagittarius_node::NodeHandle;
use sagittarius_node::api::hex;
use sagittarius_orderbook::{Action, Body, DEVNET_MARKET, ExchangeGenesis, Side, Tif};
use sagittarius_testkit::signer;
use sagittarius_types::{AccountId, Encode, Transaction, account_id};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const FUNDS: u64 = 1_000_000_000;

async fn get(node: &NodeHandle, path: &str) -> (u16, Value) {
    http(node.api_addr.unwrap(), "GET", path, None).await
}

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

fn id(who: &Ed25519Signer) -> AccountId {
    account_id(&Blake3Hasher, &who.public_key())
}

async fn send(
    cluster: &Cluster,
    node: &NodeHandle,
    who: &Ed25519Signer,
    nonce: u64,
    action: Action,
) -> String {
    let body = Body::new(vec![action]).to_canonical_bytes();
    let tx = Transaction::sign(who, cluster.net.context(), nonce, body);
    let body = format!("{{\"tx\": \"{}\"}}", hex(&tx.to_canonical_bytes()));
    let (code, json) = http(node.api_addr.unwrap(), "POST", "/tx", Some(&body)).await;
    assert_eq!(code, 200, "{json}");
    json["id"].as_str().unwrap().to_owned()
}

async fn committed(node: &NodeHandle, tx: &str) -> Value {
    for _ in 0..400 {
        let (code, json) = get(node, &format!("/tx/{tx}")).await;
        if code == 200 && json["status"] == "committed" {
            return json;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    panic!("{tx} did not commit");
}

fn place(side: Side, price: u64, lots: u64, tif: Tif) -> Action {
    Action::Place {
        market: DEVNET_MARKET,
        side,
        price,
        size: lots,
        tif,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[allow(clippy::too_many_lines)] // one scenario, read by every endpoint
async fn reads_show_the_book_accounts_and_trades() {
    let (alice, bob) = (signer(130), signer(131));
    let genesis = ExchangeGenesis::devnet([id(&alice), id(&bob)], FUNDS, None);
    let cluster = Cluster::exchange(4, "reads", genesis);
    let mut nodes = Vec::new();
    for i in 0..4 {
        nodes.push(cluster.start(i).await);
    }
    reach(&mut nodes[0], 2).await;

    // Alice rests three asks and a bid; bob takes two asks.
    let mut last = String::new();
    for (n, action) in [
        place(Side::Ask, 6_500_000, 2, Tif::Gtc),
        place(Side::Ask, 6_500_005, 1, Tif::Gtc),
        place(Side::Ask, 6_500_009, 4, Tif::PostOnly),
        place(Side::Bid, 6_499_000, 3, Tif::Gtc),
    ]
    .into_iter()
    .enumerate()
    {
        last = send(&cluster, &nodes[0], &alice, n as u64, action).await;
    }
    committed(&nodes[0], &last).await;
    let take = send(
        &cluster,
        &nodes[1],
        &bob,
        0,
        place(Side::Bid, 6_500_005, 3, Tif::Ioc),
    )
    .await;
    let receipt = committed(&nodes[2], &take).await;
    assert_eq!(receipt["receipt"]["actions"][0]["filled"], 3);
    let fill_height = receipt["height"].as_u64().unwrap();
    for node in &mut nodes {
        node.wait_for(WAIT, |s| s.applied.get() >= fill_height)
            .await
            .unwrap_or_else(|s| panic!("{s:?}"));
    }

    let node = &nodes[3];
    let (code, markets) = get(node, "/markets").await;
    assert_eq!(code, 200, "{markets}");
    assert_eq!(markets["markets"][0]["lot_size"], 10_000);
    assert_eq!(markets["assets"][1]["symbol"], "USDC");
    assert!(markets["height"].as_u64().unwrap() >= fill_height);
    assert!(markets["state_root"].is_string());
    assert!(markets["certified"].is_u64());

    let (code, book) = get(node, "/book/0?depth=1").await;
    assert_eq!(code, 200, "{book}");
    assert_eq!(book["asks"], serde_json::json!([[6_500_009u64, 4]]));
    assert_eq!(book["bids"], serde_json::json!([[6_499_000u64, 3]]));
    let (code, _) = get(node, "/book/9").await;
    assert_eq!(code, 404);
    let (code, _) = get(node, "/book/0?depth=0").await;
    assert_eq!(code, 400);

    let alice_hex = hex(id(&alice).as_bytes());
    let (code, account) = get(node, &format!("/account/{alice_hex}")).await;
    assert_eq!(code, 200, "{account}");
    assert_eq!(account["nonce"], 4);
    assert_eq!(account["open_orders"], 2);
    let usdc = &account["balances"][1];
    assert_eq!(usdc["locked"], 6_499_000u64 * 3);

    let (code, orders) = get(node, &format!("/account/{alice_hex}/orders?limit=1")).await;
    assert_eq!(code, 200, "{orders}");
    assert_eq!(orders["orders"].as_array().unwrap().len(), 1);
    let first = orders["orders"][0]["order"].as_str().unwrap().to_owned();
    let next = orders["next"].as_str().unwrap();
    assert_eq!(next, first);
    let (_, rest) = get(node, &format!("/account/{alice_hex}/orders?after={next}")).await;
    assert_eq!(rest["orders"].as_array().unwrap().len(), 1);
    assert_eq!(rest["next"], Value::Null);
    let parts: Vec<&str> = first.split('.').collect();
    let (code, order) = get(
        node,
        &format!("/order/{}/{}/{}", parts[0], parts[1], parts[2]),
    )
    .await;
    assert_eq!(code, 200, "{order}");
    assert_eq!(order["owner"], alice_hex);
    let (code, _) = get(node, "/account/zz").await;
    assert_eq!(code, 400);

    // Trades: the same on every node, polled by cursor.
    let mut pages = Vec::new();
    for node in &nodes {
        let (code, trades) = get(node, "/trades/0").await;
        assert_eq!(code, 200, "{trades}");
        pages.push(trades["trades"].clone());
    }
    assert!(pages.windows(2).all(|w| w[0] == w[1]));
    let trades = &pages[0];
    assert_eq!(trades.as_array().unwrap().len(), 2);
    assert_eq!(trades[0]["price"], 6_500_000);
    assert_eq!(trades[0]["size"], 2);
    assert_eq!(trades[1]["price"], 6_500_005);
    assert_eq!(trades[0]["taker"], hex(id(&bob).as_bytes()));
    // The fully filled ask no longer rests.
    let filled = trades[0]["maker_order"].as_str().unwrap().replace('.', "/");
    let (code, json) = get(node, &format!("/order/{filled}")).await;
    assert_eq!(code, 404, "{json}");
    assert_eq!(json["status"], "not resting");
    let cursor = trades[0]["cursor"].as_str().unwrap().to_owned();
    let (_, after) = get(node, &format!("/trades/0?after={cursor}")).await;
    assert_eq!(after["trades"].as_array().unwrap().len(), 1);
    let next = after["next"].as_str().unwrap().to_owned();
    let (_, caught_up) = get(node, &format!("/trades/0?after={next}")).await;
    assert!(caught_up["trades"].as_array().unwrap().is_empty());
    assert_eq!(caught_up["next"], next, "polling keeps its place");
    let (code, _) = get(node, "/trades/0?after=1.2").await;
    assert_eq!(code, 400);
    let (_, mine) = get(node, &format!("/account/{alice_hex}/trades")).await;
    assert_eq!(
        mine["trades"].as_array().unwrap().len(),
        2,
        "alice made both"
    );

    // A restart rebuilds recent fills by replaying finalized blocks.
    nodes.pop().unwrap().stop().await.unwrap();
    let mut back = cluster.start(3).await;
    back.wait_for(WAIT, |s| s.started).await.expect("started");
    let (_, replayed) = get(&back, "/trades/0").await;
    assert_eq!(&replayed["trades"], trades);
    nodes.push(back);
    for node in nodes {
        node.stop().await.unwrap();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_key_value_chain_has_no_order_book() {
    let cluster = Cluster::new(4, "kvreads");
    let mut nodes = Vec::new();
    for i in 0..4 {
        nodes.push(cluster.start(i).await);
    }
    reach(&mut nodes[0], 1).await;
    for path in ["/markets", "/book/0", "/trades/0"] {
        let (code, json) = get(&nodes[0], path).await;
        assert_eq!(code, 404, "{path}: {json}");
    }
    for node in nodes {
        node.stop().await.unwrap();
    }
}
