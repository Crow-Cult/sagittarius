//! W4.5 end to end (D-212, D-214): on a version 4 chain, a Solana wallet
//! approves an agent through `POST /entry` at one node; the agent trades
//! through another, its fill credited to the wallet account; the readings,
//! proofs, refusals and the revocation agree on every node.

mod common;

use std::net::SocketAddr;
use std::time::Duration;

use common::{Cluster, WAIT, reach};
use ed25519_dalek::Signer as _;
use sagittarius_crypto::{Blake3Hasher, Ed25519Signer};
use sagittarius_execution::tree::{self, StateProof};
use sagittarius_node::NodeHandle;
use sagittarius_node::api::{hex, unhex};
use sagittarius_orderbook::wallet::{
    AgentTransaction, Proof, SolanaFormat, Wallet, WalletAction, WalletOp,
};
use sagittarius_orderbook::{Action, Body, DEVNET_MARKET, ExchangeGenesis, Side, Tif, element};
use sagittarius_testkit::signer;
use sagittarius_types::{
    AccountId, DecodeLimits, ENTRY_AGENT_TRANSACTION, ENTRY_WALLET_ACTION, Encode, ProtocolContext,
    PublicKeyBytes, SignatureBytes, StateCertificate, Transaction, account_id, decode_exact,
    decode_exact_with,
};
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

async fn get(node: &NodeHandle, path: &str) -> (u16, Value) {
    http(node.api_addr.unwrap(), "GET", path, None).await
}

/// `POST /entry`: the status and answer.
async fn submit(node: &NodeHandle, entry: &[u8]) -> (u16, Value) {
    let body = format!("{{\"entry\": \"{}\"}}", hex(entry));
    http(node.api_addr.unwrap(), "POST", "/entry", Some(&body)).await
}

async fn committed(node: &NodeHandle, id: &str) -> Value {
    for _ in 0..800 {
        let (code, json) = get(node, &format!("/tx/{id}")).await;
        if code == 200 && json["status"] == "committed" {
            return json;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("{id} did not commit");
}

fn wallet_key() -> ed25519_dalek::SigningKey {
    ed25519_dalek::SigningKey::from_bytes(&[0x21; 32])
}

fn wallet() -> Wallet {
    Wallet::Solana(PublicKeyBytes::new(wallet_key().verifying_key().to_bytes()))
}

fn account() -> AccountId {
    wallet().account(&Blake3Hasher)
}

fn agent() -> Ed25519Signer {
    Ed25519Signer::from_seed([0x41; 32])
}

/// A wallet action signed by the Solana wallet over its raw text.
fn wallet_entry(context: &ProtocolContext, nonce: u64, op: WalletOp) -> Vec<u8> {
    let mut action = WalletAction {
        wallet: wallet(),
        nonce,
        op,
        proof: Proof::Solana {
            format: SolanaFormat::RawText,
            signature: SignatureBytes::new([0; 64]),
        },
    };
    let signature = wallet_key().sign(&action.solana_message(context, SolanaFormat::RawText));
    action.proof = Proof::Solana {
        format: SolanaFormat::RawText,
        signature: SignatureBytes::new(signature.to_bytes()),
    };
    let mut entry = vec![ENTRY_WALLET_ACTION];
    action.encode(&mut entry);
    entry
}

fn agent_entry(context: &ProtocolContext, approval: u64, nonce: u64, action: Action) -> Vec<u8> {
    let body = Body::new(vec![action]).to_canonical_bytes();
    let tx = AgentTransaction::sign(&agent(), context, account(), approval, nonce, body);
    let mut entry = vec![ENTRY_AGENT_TRANSACTION];
    tx.encode(&mut entry);
    entry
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

/// The agent's record as `/account/{id}` shows it, once `node` shows one.
async fn agents(node: &NodeHandle) -> Value {
    let (code, json) = get(node, &format!("/account/{}", hex(account().as_bytes()))).await;
    assert_eq!(code, 200, "{json}");
    json["agents"].clone()
}

/// `/proof/agent` at a certified height at or above `height`.
async fn agent_proof(node: &NodeHandle, height: u64) -> Value {
    let path = format!(
        "/proof/agent/{}/{}",
        hex(account().as_bytes()),
        hex(agent().public_key().as_bytes())
    );
    for _ in 0..800 {
        let (code, json) = get(node, &path).await;
        if code == 200 && json["height"].as_u64().is_some_and(|h| h >= height) {
            return json;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("no agent proof at or above {height}");
}

/// The answer's certificate verifies under the genesis set and names its
/// root, and the proof proves `element` (or absence) against that root.
fn check_proof(cluster: &Cluster, answer: &Value, element: Option<&[u8]>) {
    let bytes = |v: &Value| unhex(v.as_str().unwrap()).unwrap();
    let cert: StateCertificate =
        decode_exact_with(&bytes(&answer["certificate"]), &cluster.net.wire()).unwrap();
    let verified = cluster
        .net
        .cert_verifier()
        .verify_state_cert(&cert)
        .expect("a valid certificate");
    let claim = verified.claim();
    assert_eq!(claim.commitment, sagittarius_types::COMMITMENT_TREE);
    assert_eq!(hex(claim.state_root.as_bytes()), answer["root"]);
    let key = element::agent_key(&account(), &agent().public_key());
    assert_eq!(answer["key"], hex(&key));
    let proof: StateProof = decode_exact(
        &bytes(&answer["proof"]),
        DecodeLimits::new(u32::MAX, u32::MAX),
    )
    .unwrap();
    let proven = tree::verify(&Blake3Hasher, &claim.state_root, &key, &proof, element::key)
        .expect("the proof holds");
    assert_eq!(proven, element, "{answer}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[allow(clippy::too_many_lines)] // one scenario, through every route it touches
async fn a_wallet_approves_an_agent_that_trades_through_any_node() {
    let maker = signer(150);
    let maker_id = account_id(&Blake3Hasher, &maker.public_key());
    let genesis = ExchangeGenesis::devnet([account(), maker_id], FUNDS, None);
    let cluster = Cluster::exchange_v4(4, "wallets", genesis);
    let ctx = *cluster.net.context();
    assert!(ctx.is_v4());
    let mut nodes = Vec::new();
    for i in 0..4 {
        nodes.push(cluster.start(i).await);
    }
    reach(&mut nodes[0], 2).await;

    // Before approval, an agent transaction is refused before its
    // signature, with a reason.
    let early = agent_entry(&ctx, 0, 0, place(Side::Bid, 6_000_000, 1, Tif::Gtc));
    let (code, json) = submit(&nodes[1], &early).await;
    assert_eq!(code, 400, "{json}");
    assert!(
        json["error"].as_str().unwrap().contains("unknown agent"),
        "{json}"
    );

    // The wallet approves the agent at node 0; every node commits it.
    let approve = wallet_entry(
        &ctx,
        0,
        WalletOp::Approve {
            agent: agent().public_key(),
            name: b"Laptop".to_vec(),
        },
    );
    let (code, json) = submit(&nodes[0], &approve).await;
    assert_eq!(code, 200, "{json}");
    assert_eq!(json["status"], "admitted");
    let approved = committed(&nodes[3], json["id"].as_str().unwrap()).await;
    assert_eq!(approved["receipt"]["kind"], "wallet");
    assert_eq!(approved["receipt"]["outcome"], "approved");
    let approved_at = approved["height"].as_u64().unwrap();
    // A second submission of the same entry is known.
    assert_eq!(
        submit(&nodes[0], &approve).await.0,
        400,
        "its nonce is used"
    );
    for node in &mut nodes {
        node.wait_for(WAIT, |s| s.applied.get() >= approved_at)
            .await
            .unwrap_or_else(|s| panic!("{s:?}"));
    }
    for node in &nodes {
        let agents = agents(node).await;
        assert_eq!(agents.as_array().map(Vec::len), Some(1), "{agents}");
        assert_eq!(agents[0]["key"], hex(agent().public_key().as_bytes()));
        assert_eq!(agents[0]["name"], "Laptop");
        assert_eq!(agents[0]["approval"], 0);
    }

    // An agent transaction behind a gap (nonce 5 while 0 is next) is never
    // proposable, so the other nodes hold it only if node 0 gossiped it
    // (D-87, D-214).
    let waiting = agent_entry(&ctx, 0, 5, place(Side::Bid, 6_000_000, 1, Tif::Gtc));
    let (code, json) = submit(&nodes[0], &waiting).await;
    assert_eq!(code, 200, "{json}");
    for node in &mut nodes[1..] {
        node.wait_for(WAIT, |s| s.txs_gossiped_in >= 1 && s.mempool_txs >= 1)
            .await
            .unwrap_or_else(|s| panic!("not gossiped: {s:?}"));
    }

    // A maker rests an ask; the agent, through node 1, takes it: the fill is
    // the wallet account's.
    let ask = Body::new(vec![place(Side::Ask, 6_400_000, 2, Tif::Gtc)]).to_canonical_bytes();
    let tx = Transaction::sign(&maker, &ctx, 0, ask);
    let body = format!("{{\"tx\": \"{}\"}}", hex(&tx.to_canonical_bytes()));
    let (code, json) = http(nodes[2].api_addr.unwrap(), "POST", "/tx", Some(&body)).await;
    assert_eq!(code, 200, "{json}");
    committed(&nodes[2], json["id"].as_str().unwrap()).await;
    let bid = agent_entry(&ctx, 0, 0, place(Side::Bid, 6_400_000, 2, Tif::Ioc));
    let (code, json) = submit(&nodes[1], &bid).await;
    assert_eq!(code, 200, "{json}");
    let taken = committed(&nodes[3], json["id"].as_str().unwrap()).await;
    assert_eq!(taken["receipt"]["kind"], "applied", "{taken}");
    assert_eq!(taken["receipt"]["actions"][0]["filled"], 2);
    let fill_at = taken["height"].as_u64().unwrap();
    nodes[3]
        .wait_for(WAIT, |s| s.applied.get() >= fill_at)
        .await
        .unwrap();
    let (_, trades) = get(
        &nodes[3],
        &format!("/account/{}/trades", hex(account().as_bytes())),
    )
    .await;
    assert_eq!(
        trades["trades"].as_array().map(Vec::len),
        Some(1),
        "{trades}"
    );
    assert_eq!(trades["trades"][0]["taker"], hex(account().as_bytes()));

    // Refused before the signature: another approval; refused off the loop:
    // a bad signature; a transfer is not an agent's to send.
    let other = agent_entry(&ctx, 7, 1, place(Side::Bid, 6_000_000, 1, Tif::Gtc));
    let (code, json) = submit(&nodes[0], &other).await;
    assert_eq!(code, 400, "{json}");
    assert!(
        json["error"].as_str().unwrap().contains("approved again"),
        "{json}"
    );
    let mut forged = agent_entry(&ctx, 0, 1, place(Side::Bid, 6_000_000, 1, Tif::Gtc));
    let last = forged.len() - 1;
    forged[last] ^= 1;
    let (code, json) = submit(&nodes[0], &forged).await;
    assert_eq!(code, 400, "{json}");
    assert!(
        json["error"].as_str().unwrap().contains("does not verify"),
        "{json}"
    );
    let transfer = agent_entry(
        &ctx,
        0,
        1,
        Action::Transfer {
            asset: sagittarius_orderbook::DEVNET_USDC,
            to: maker_id,
            amount: 1,
        },
    );
    assert_eq!(submit(&nodes[0], &transfer).await.0, 400);

    // The agent's record is proven against the certified tree.
    let proven = agent_proof(&nodes[2], fill_at).await;
    let record = element::agent(
        &account(),
        &agent().public_key(),
        0,
        proven["record"]["expires_at"].as_u64().unwrap(),
        1,
        b"Laptop",
    );
    check_proof(&cluster, &proven, Some(&record));
    assert_eq!(proven["record"]["nonce"], 1);
    assert_eq!(proven["record"]["name"], "Laptop");

    // Revoked at node 3: then refused everywhere, and proven absent.
    let revoke = wallet_entry(
        &ctx,
        1,
        WalletOp::Revoke {
            agent: agent().public_key(),
        },
    );
    let (code, json) = submit(&nodes[3], &revoke).await;
    assert_eq!(code, 200, "{json}");
    let revoked = committed(&nodes[0], json["id"].as_str().unwrap()).await;
    assert_eq!(revoked["receipt"]["outcome"], "revoked");
    let revoked_at = revoked["height"].as_u64().unwrap();
    for node in &mut nodes {
        node.wait_for(WAIT, |s| s.applied.get() >= revoked_at)
            .await
            .unwrap();
    }
    let after = agent_entry(&ctx, 0, 1, place(Side::Bid, 6_000_000, 1, Tif::Gtc));
    for node in &nodes {
        let (code, json) = submit(node, &after).await;
        assert_eq!(code, 400, "{json}");
        assert!(
            json["error"].as_str().unwrap().contains("unknown agent"),
            "{json}"
        );
        assert_eq!(agents(node).await, serde_json::json!([]));
    }
    // The revoked agent's lane is dead: every node drops what it held.
    for node in &mut nodes {
        node.wait_for(WAIT, |s| s.mempool_txs == 0)
            .await
            .unwrap_or_else(|s| panic!("the dead lane is still held: {s:?}"));
    }
    let absent = agent_proof(&nodes[1], revoked_at).await;
    check_proof(&cluster, &absent, None);
    assert_eq!(absent["record"], Value::Null);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn wallet_entry_gossip_is_checked_off_the_loop_and_a_forgery_mutes_its_peer() {
    use sagittarius_network::{Config, FrameLimits, Identity, Local, Transport};
    use sagittarius_types::{ConsensusMsg, Payload};

    let genesis = ExchangeGenesis::devnet([account()], FUNDS, None);
    let cluster = Cluster::exchange_v4(4, "wallet-gossip", genesis);
    let ctx = *cluster.net.context();
    let mut nodes = Vec::new();
    for i in 0..3 {
        nodes.push(cluster.start(i).await);
    }
    // Validator 3 runs a bare transport.
    let net = &cluster.net;
    let keys = &cluster.keys[3];
    let local = Local {
        context: ctx,
        keys: keys.clone(),
        identity: Identity::sign(net.signer(3), &ctx, &keys.public),
        limits: FrameLimits::new(net.wire()),
    };
    let mut config = Config::new(net.id(3), cluster.addrs[&net.id(3)]);
    config.peers = cluster.addrs.clone();
    config.backoff_min = Duration::from_millis(10);
    let (rogue, _inbox) = Transport::start(local, config).await.unwrap();
    for node in &mut nodes {
        reach(node, 3).await;
    }

    // A valid approval, gossiped: every node admits it, and it commits.
    let approve = wallet_entry(
        &ctx,
        0,
        WalletOp::Approve {
            agent: agent().public_key(),
            name: b"Laptop".to_vec(),
        },
    );
    // The rogue's dials may still be under way: sent again until every
    // node has it (a copy already held is a duplicate, not counted).
    let gossip = ConsensusMsg::Entries(Payload {
        transactions: vec![approve],
    });
    for _ in 0..400 {
        let _ = rogue.broadcast(&gossip);
        tokio::time::sleep(Duration::from_millis(50)).await;
        if nodes.iter().all(|n| n.status().txs_gossiped_in >= 1) {
            break;
        }
    }
    for node in &nodes {
        assert_eq!(node.status().txs_gossiped_in, 1, "{:?}", node.status());
    }
    for node in &nodes {
        for _ in 0..800 {
            if agents(node).await.as_array().is_some_and(|a| a.len() == 1) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert_eq!(agents(node).await.as_array().map(Vec::len), Some(1));
    }

    // A forged wallet action beside a valid entry: dropped whole, the peer
    // muted, and its next valid gossip dropped unchecked.
    let revoke = |nonce| {
        wallet_entry(
            &ctx,
            nonce,
            WalletOp::Revoke {
                agent: agent().public_key(),
            },
        )
    };
    let mut forged = revoke(1);
    let last = forged.len() - 1;
    forged[last] ^= 1;
    let _ = rogue.broadcast(&ConsensusMsg::Entries(Payload {
        transactions: vec![revoke(1), forged],
    }));
    for node in &mut nodes {
        node.wait_for(WAIT, |s| s.gossip_mutes >= 1)
            .await
            .unwrap_or_else(|s| panic!("{s:?}"));
    }
    let _ = rogue.broadcast(&ConsensusMsg::Entries(Payload {
        transactions: vec![revoke(1)],
    }));
    for node in &mut nodes {
        let s = node
            .wait_for(WAIT, |s| s.gossip_dropped >= 2)
            .await
            .unwrap_or_else(|s| panic!("{s:?}"));
        assert_eq!(s.gossip_bad_entries, 1);
        assert_eq!(s.txs_gossiped_in, 1, "nothing more from the faulty peer");
        assert_eq!(s.mempool_txs, 0);
    }
    // The agent is still approved everywhere.
    for node in &nodes {
        assert_eq!(agents(node).await.as_array().map(Vec::len), Some(1));
    }
    rogue.shutdown().await;
    for node in nodes {
        node.stop().await.unwrap();
    }
}
