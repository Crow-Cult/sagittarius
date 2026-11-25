//! E8.4 end to end (D-205): a node serves state proofs at its newest
//! certified height and the epoch links a light client needs; everything it
//! answers is checked here the way the browser will check it, from the
//! genesis set: links, certificate signatures, the proofs against the
//! certified root, and the values against the elements proven.

mod common;

use std::net::SocketAddr;

use common::{Cluster, WAIT, reach};
use sagittarius_crypto::{Blake3Hasher, Blake3IdScheme, Ed25519Verifier};
use sagittarius_execution::tree::{self, StateProof};
use sagittarius_node::NodeHandle;
use sagittarius_node::api::{hex, unhex};
use sagittarius_orderbook::{
    Action, Body, DEVNET_BTC, DEVNET_MARKET, DEVNET_USDC, ExchangeGenesis, OrderId, Side, Tif,
    element,
};
use sagittarius_testkit::signer;
use sagittarius_types::{
    AccountId, CertVerifier, DecodeLimits, Digest, Encode, EpochLink, EpochNumber, Height,
    StateCertificate, Transaction, ValidatorSet, account_id, decode_exact, decode_exact_with,
    entries_hash,
};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const FUNDS: u64 = 1 << 40;

async fn get(node: &NodeHandle, path: &str) -> (u16, Value) {
    get_at(node.api_addr.unwrap(), path).await
}

async fn get_at(addr: SocketAddr, path: &str) -> (u16, Value) {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let request = format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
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

async fn post(node: &NodeHandle, body: &str) {
    let mut stream = TcpStream::connect(node.api_addr.unwrap()).await.unwrap();
    let request = format!(
        "POST /tx HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).await.unwrap();
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
}

fn alice() -> sagittarius_crypto::Ed25519Signer {
    signer(140)
}

fn alice_id() -> AccountId {
    account_id(&Blake3Hasher, &alice().public_key())
}

fn v3_cluster(tag: &str) -> Cluster {
    Cluster::exchange_v3(4, tag, ExchangeGenesis::devnet([alice_id()], FUNDS, None))
}

/// Alice rests `count` asks, nonces from `from`.
async fn rest_asks(cluster: &Cluster, node: &NodeHandle, from: u64, count: u64) {
    for nonce in from..from + count {
        let body = Body::new(vec![Action::Place {
            market: DEVNET_MARKET,
            side: Side::Ask,
            price: 6_500_000 + nonce,
            size: 1,
            tif: Tif::Gtc,
        }])
        .to_canonical_bytes();
        let tx = Transaction::sign(&alice(), cluster.net.context(), nonce, body);
        post(
            node,
            &format!("{{\"tx\": \"{}\"}}", hex(&tx.to_canonical_bytes())),
        )
        .await;
    }
}

fn bytes(value: &Value) -> Vec<u8> {
    unhex(value.as_str().expect("hex")).expect("valid hex")
}

/// The certificate an answer names, verified under `certs`, and its root.
fn certified_root(
    certs: &CertVerifier<Ed25519Verifier>,
    cluster: &Cluster,
    body: &Value,
) -> Digest {
    let cert: StateCertificate =
        decode_exact_with(&bytes(&body["certificate"]), &cluster.net.wire()).unwrap();
    let verified = certs.verify_state_cert(&cert).expect("a valid certificate");
    let claim = verified.claim();
    assert_eq!(claim.commitment, sagittarius_types::COMMITMENT_TREE);
    assert_eq!(claim.height.get(), body["height"].as_u64().unwrap());
    assert_eq!(hex(claim.block_id.as_bytes()), body["block_id"]);
    assert_eq!(hex(claim.state_root.as_bytes()), body["root"]);
    claim.state_root
}

/// Checks one proven entry against `root`; the element proven, if present.
fn check_entry(root: &Digest, entry: &Value, key: &[u8]) -> Option<Vec<u8>> {
    assert_eq!(bytes(&entry["key"]), key);
    let proof: StateProof = decode_exact(
        &bytes(&entry["proof"]),
        DecodeLimits::new(u32::MAX, u32::MAX),
    )
    .unwrap();
    let proven = tree::verify(&Blake3Hasher, root, key, &proof, element::key)
        .expect("the proof holds")
        .map(<[u8]>::to_vec);
    assert_eq!(
        proven,
        entry["element"].as_str().map(|_| bytes(&entry["element"]))
    );
    // A changed sibling or value never verifies.
    let mut forged = proof.clone();
    if let Some(s) = forged.siblings.first_mut() {
        let mut b = *s.as_bytes();
        b[0] ^= 1;
        *s = Digest::new(b);
        assert!(tree::verify(&Blake3Hasher, root, key, &forged, element::key).is_err());
    }
    proven
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[allow(clippy::too_many_lines)]
async fn proofs_of_an_account_and_its_orders_verify_from_genesis() {
    let cluster = v3_cluster("proofs");
    let mut nodes = Vec::new();
    for i in 0..4 {
        nodes.push(cluster.start(i).await);
    }
    reach(&mut nodes[0], 2).await;
    rest_asks(&cluster, &nodes[0], 0, 3).await;
    for node in &mut nodes {
        node.wait_for(WAIT, |s| s.tree_certified >= 30)
            .await
            .unwrap_or_else(|s| panic!("{s:?}"));
    }
    let certs = cluster.net.cert_verifier();
    let (code, body) = get(
        &nodes[1],
        &format!("/proof/account/{}", hex(alice_id().as_bytes())),
    )
    .await;
    assert_eq!(code, 200, "{body}");
    let root = certified_root(&certs, &cluster, &body);
    let height = body["height"].as_u64().unwrap();

    // The nonce and both balances, proven; their values are compared with
    // the store's replay once the nodes stop.
    let nonce = check_entry(&root, &body["nonce"], &element::nonce_key(&alice_id()))
        .expect("alice has sent");
    let nonce_value = body["nonce"]["value"].clone();
    let balances = body["balances"].as_array().unwrap().clone();
    assert_eq!(balances.len(), 2, "every configured asset");
    let proven_balances: Vec<Option<Vec<u8>>> = balances
        .iter()
        .zip([DEVNET_BTC, DEVNET_USDC])
        .map(|(entry, asset)| {
            assert_eq!(entry["asset"], asset.0);
            check_entry(&root, entry, &element::balance_key(&alice_id(), asset))
        })
        .collect();
    assert!(
        balances[0]["locked"].as_u64().unwrap() > 0,
        "the asks lock BTC: {body}"
    );

    // An account that never existed: everything proven absent.
    let stranger = AccountId::new(Digest::new([0xEE; 32]));
    let (code, empty) = get(
        &nodes[2],
        &format!("/proof/account/{}", hex(stranger.as_bytes())),
    )
    .await;
    assert_eq!(code, 200, "{empty}");
    let root2 = certified_root(&certs, &cluster, &empty);
    assert_eq!(
        check_entry(&root2, &empty["nonce"], &element::nonce_key(&stranger)),
        None
    );
    assert_eq!(empty["nonce"]["value"], 0);
    assert_eq!(
        empty["balances"].as_array().unwrap().len(),
        2,
        "every asset, even absent"
    );
    for entry in empty["balances"].as_array().unwrap() {
        let asset = sagittarius_orderbook::AssetId(
            u32::try_from(entry["asset"].as_u64().unwrap()).unwrap(),
        );
        assert_eq!(
            check_entry(&root2, entry, &element::balance_key(&stranger, asset)),
            None
        );
        assert_eq!(entry["available"], 0);
    }

    // Alice's resting orders, each by its ID, and one that never was.
    let (_, listed) = get(
        &nodes[0],
        &format!("/account/{}/orders", hex(alice_id().as_bytes())),
    )
    .await;
    let listed = listed["orders"].as_array().unwrap().clone();
    assert_eq!(listed.len(), 3, "{listed:?}");
    let mut order_bodies = Vec::new();
    for o in &listed {
        let text = o["order"].as_str().unwrap();
        let id = sagittarius_node::reads::parse_order_id(text).unwrap();
        let (code, body) = get(&nodes[3], &format!("/proof/order/0/{text}")).await;
        assert_eq!(code, 200, "{body}");
        let root = certified_root(&certs, &cluster, &body);
        let proven = check_entry(&root, &body, &element::order_key(DEVNET_MARKET, id));
        assert_eq!(proven.is_some(), !body["resting"].is_null());
        order_bodies.push((id, body, proven));
    }
    let never = OrderId::new(1, 99, 0);
    let (code, body) = get(&nodes[0], "/proof/order/0/1.99.0").await;
    assert_eq!(code, 200, "{body}");
    let root = certified_root(&certs, &cluster, &body);
    assert_eq!(
        check_entry(&root, &body, &element::order_key(DEVNET_MARKET, never)),
        None
    );
    assert!(body["resting"].is_null());

    // Refusals.
    assert_eq!(get(&nodes[0], "/proof/order/9/1.0.0").await.0, 404);
    assert_eq!(get(&nodes[0], "/proof/order/0/1.0").await.0, 400);
    assert_eq!(get(&nodes[0], "/proof/account/abcd").await.0, 400);
    let (code, epochs) = get(&nodes[0], "/epochs?from=0").await;
    assert_eq!(code, 200, "{epochs}");
    assert_eq!(
        epochs["links"].as_array().unwrap().len(),
        0,
        "still epoch 0"
    );
    assert!(epochs["next"].is_null());
    assert_eq!(get(&nodes[0], "/epochs?from=x").await.0, 400);

    // Stopped and restarted alone (no quorum, so nothing new certifies), a
    // node still answers from the tree it rebuilt at its newest certified
    // height.
    let before = height;
    for node in nodes {
        node.stop().await.unwrap();
    }
    // What was proven is what the store replays to at those heights.
    let replay = cluster.replay(0, height);
    let book = replay.exchange().unwrap();
    assert_eq!(nonce, element::nonce(&alice_id(), book.nonce(&alice_id())));
    assert_eq!(nonce_value, book.nonce(&alice_id()));
    for ((entry, asset), proven) in balances
        .iter()
        .zip([DEVNET_BTC, DEVNET_USDC])
        .zip(&proven_balances)
    {
        let b = book.balance(&alice_id(), asset);
        assert_eq!(
            proven.as_deref(),
            Some(element::balance(&alice_id(), asset, b.available, b.locked).as_slice())
        );
        assert_eq!(entry["available"], b.available);
        assert_eq!(entry["locked"], b.locked);
    }
    for (id, body, proven) in &order_bodies {
        let at = body["height"].as_u64().unwrap();
        let replay = cluster.replay(0, at);
        let resting = replay.exchange().unwrap().order(*id);
        assert_eq!(
            proven.clone(),
            resting.map(|o| element::order(o.market, *id, &o.owner, o.side, o.price, o.remaining))
        );
        if let Some(o) = resting {
            assert_eq!(body["resting"]["remaining"], o.remaining);
            assert_eq!(body["resting"]["owner"], hex(alice_id().as_bytes()));
            assert_eq!(body["resting"]["side"], "ask");
        }
    }
    let mut alone = cluster.start(2).await;
    alone.wait_for(WAIT, |s| s.started).await.expect("started");
    let (code, body) = get(
        &alone,
        &format!("/proof/account/{}", hex(alice_id().as_bytes())),
    )
    .await;
    assert_eq!(code, 200, "{body}");
    certified_root(&certs, &cluster, &body);
    assert!(body["height"].as_u64().unwrap() >= before);
    alone.stop().await.unwrap();
}

/// Before version 3 there is nothing to prove against; the epoch links of a
/// version 2 chain are served (D-205).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn version_2_serves_epoch_links_but_no_proofs() {
    let cluster = Cluster::exchange_v2(
        4,
        "noproofs",
        ExchangeGenesis::devnet([alice_id()], FUNDS, None),
    );
    let mut nodes = Vec::new();
    for i in 0..4 {
        nodes.push(cluster.start(i).await);
    }
    reach(&mut nodes[0], 25).await;
    let (code, body) = get(
        &nodes[0],
        &format!("/proof/account/{}", hex(alice_id().as_bytes())),
    )
    .await;
    assert_eq!(code, 404, "{body}");
    assert!(body["error"].as_str().unwrap().contains("version 3"));
    assert_eq!(get(&nodes[0], "/epochs").await.0, 200);
    for node in nodes {
        node.stop().await.unwrap();
    }
}

/// D-171 for clients: across an epoch boundary on version 3, a client
/// holding only the genesis set takes epoch 0's link, proves epoch 1's set
/// from it, and checks a proof certified in epoch 1 under that set.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_learns_the_next_set_by_its_link_and_checks_a_later_proof() {
    let cluster = v3_cluster("proofs-epochs");
    let mut nodes = Vec::new();
    for i in 0..4 {
        nodes.push(cluster.start(i).await);
    }
    reach(&mut nodes[0], 2).await;
    rest_asks(&cluster, &nodes[0], 0, 1).await;
    for node in &mut nodes {
        node.wait_for(WAIT, |s| s.epoch == 1 && s.tree_certified >= 1_020)
            .await
            .unwrap_or_else(|s| panic!("{s:?}"));
    }
    let genesis = cluster.net.cert_verifier();
    let (code, body) = get(&nodes[1], "/epochs?from=0").await;
    assert_eq!(code, 200, "{body}");
    assert_eq!(body["epoch"], 1);
    assert!(body["next"].is_null());
    let links = body["links"].as_array().unwrap();
    assert_eq!(links.len(), 1);
    let link: EpochLink =
        decode_exact_with(&bytes(&links[0]["link"]), &cluster.net.wire()).unwrap();
    assert_eq!(links[0]["validators"].as_array().unwrap().len(), 4);
    // The link proves the next set: a boundary certificate of the genesis
    // set naming the set's hash.
    let boundary = genesis.verify_state_cert(&link.certificate).unwrap();
    let next = EpochNumber::new(1);
    assert_eq!(boundary.claim().height, Height::new(1_000));
    assert_eq!(
        boundary.claim().commitment,
        sagittarius_types::COMMITMENT_LTHASH
    );
    assert_eq!(
        boundary.claim().next_set_hash,
        Some(entries_hash(&Blake3Hasher, next, &link.validators))
    );
    let set = ValidatorSet::try_new(next, link.validators.clone(), &Blake3IdScheme).unwrap();
    let epoch_1 = genesis.for_epoch(&set, boundary.claim().block_id);
    let (code, empty) = get(&nodes[1], "/epochs?from=1").await;
    assert_eq!(code, 200);
    assert_eq!(empty["links"].as_array().unwrap().len(), 0);

    let (code, body) = get(
        &nodes[2],
        &format!("/proof/account/{}", hex(alice_id().as_bytes())),
    )
    .await;
    assert_eq!(code, 200, "{body}");
    assert_eq!(body["epoch"], 1);
    let root = certified_root(&epoch_1, &cluster, &body);
    let cert: StateCertificate =
        decode_exact_with(&bytes(&body["certificate"]), &cluster.net.wire()).unwrap();
    assert!(
        genesis.verify_state_cert(&cert).is_err(),
        "epoch 1's certificate checks under epoch 1's set, not genesis's"
    );
    assert!(check_entry(&root, &body["nonce"], &element::nonce_key(&alice_id())).is_some());
    for node in nodes {
        node.stop().await.unwrap();
    }
}

/// E8.7 (D-197, D-205): an honest change is provable within ten heights. A
/// transaction committed at height c is proven by the node at the first
/// certified height at or above c, at most c + 9 (`CERTIFY_EVERY`), as soon
/// as that height's commitment 2 certificate forms (the node then reports it
/// as its newest), so the light client marks it verified at its next look.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_is_proven_at_the_first_certified_height_after_its_block() {
    let cluster = v3_cluster("proof-latency");
    let mut nodes = Vec::new();
    for i in 0..4 {
        nodes.push(cluster.start(i).await);
    }
    reach(&mut nodes[0], 2).await;
    let path = format!("/proof/account/{}", hex(alice_id().as_bytes()));
    // Watch the node's proofs from before the change, as fast as it answers.
    let node = nodes[1].api_addr.unwrap();
    let watching = {
        let path = path.clone();
        tokio::spawn(async move {
            // (proof height, proven nonce, the node's newest tree
            // certificate just before the proof was asked for)
            let mut seen: Vec<(u64, u64, u64)> = Vec::new();
            let mut after = 0;
            let deadline = tokio::time::Instant::now() + WAIT;
            while tokio::time::Instant::now() < deadline {
                let (_, status) = get_at(node, "/status").await;
                let newest = status["tree_certified"].as_u64().unwrap_or(0);
                let (code, body) = get_at(node, &path).await;
                if code == 200 {
                    let height = body["height"].as_u64().unwrap();
                    let nonce = body["nonce"]["value"].as_u64().unwrap();
                    if seen.last() != Some(&(height, nonce, newest)) {
                        seen.push((height, nonce, newest));
                    }
                    // Keep watching a while after the change is proven.
                    if nonce == 1 && seen.len() > 1 {
                        after += 1;
                        if after > 50 {
                            return seen;
                        }
                    }
                }
                tokio::time::sleep(std::time::Duration::from_millis(2)).await;
            }
            panic!("the change was never proven: {seen:?}");
        })
    };
    let body = Body::new(vec![Action::Place {
        market: DEVNET_MARKET,
        side: Side::Ask,
        price: 6_500_000,
        size: 1,
        tif: Tif::Gtc,
    }])
    .to_canonical_bytes();
    let tx = Transaction::sign(&alice(), cluster.net.context(), 0, body);
    let id = hex(tx.id(&Blake3Hasher, cluster.net.context()).as_bytes());
    post(
        &nodes[0],
        &format!("{{\"tx\": \"{}\"}}", hex(&tx.to_canonical_bytes())),
    )
    .await;
    let seen = watching.await.unwrap();
    let committed = loop {
        let (code, status) = get(&nodes[1], &format!("/tx/{id}")).await;
        if code == 200 && status["status"] == "committed" {
            break status["height"].as_u64().unwrap();
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    };
    let first_certified = committed.div_ceil(10) * 10;
    let &(proven_at, _, _) = seen.iter().find(|(_, nonce, _)| *nonce == 1).unwrap();
    // Every proof below the change's block holds the old nonce, and the
    // first that covers it is at the first certified height after it.
    assert!(
        seen.iter()
            .all(|&(h, nonce, _)| (h < committed) == (nonce == 0)),
        "committed at {committed}: {seen:?}"
    );
    // That proof is served while its certificate is the node's newest: as
    // soon as it forms, not a certificate later.
    assert!(
        seen.iter()
            .any(|&(h, _, newest)| h == first_certified && newest == first_certified),
        "committed at {committed}: {seen:?}"
    );
    assert_eq!(
        proven_at, first_certified,
        "committed at {committed}, proven at {proven_at}: {seen:?}"
    );
    assert!(proven_at - committed < 10);
    for node in nodes {
        node.stop().await.unwrap();
    }
}
