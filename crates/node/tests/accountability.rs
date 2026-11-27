//! E9.3 (D-218, D-221) end to end: a validator that signs two conflicting
//! votes is caught by the node that receives both, which persists the
//! evidence before acting on it and holds it across a restart; the evidence
//! reaches other validators by gossip alone, anyone may submit it, and it
//! is proposed and committed, the offender slashed at the correlated rate
//! and removed from the next epoch's set. And the
//! state-claim journal: a node that would sign a claim conflicting with one
//! it signed before refuses, and signs no more.

mod common;

use std::net::SocketAddr;
use std::time::Duration;

use common::{Cluster, STAKE, WAIT, assert_one_chain, reach};
use sagittarius_network::{Config, FrameLimits, Identity, Local, Transport};
use sagittarius_node::NodeHandle;
use sagittarius_node::api::hex;
use sagittarius_types::{
    BlockId, ConsensusMsg, Digest, Encode, EpochNumber, Evidence, Height, Round, StateClaim,
    VotingPower, decode_exact_with,
};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const BOND: u64 = 10_000;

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
const ROGUE: usize = 4;

/// Validator `i` as a bare transport, dialing every validator.
async fn bare(cluster: &Cluster, i: usize) -> Transport {
    let net = &cluster.net;
    let keys = &cluster.keys[i];
    let local = Local {
        context: *net.context(),
        keys: keys.clone(),
        identity: Identity::sign(net.signer(i), net.context(), &keys.public),
        limits: FrameLimits::new(net.wire()),
    };
    let mut config = Config::new(net.id(i), cluster.addrs[&net.id(i)]);
    config.peers = cluster.addrs.clone();
    config.backoff_min = Duration::from_millis(10);
    Transport::start(local, config).await.unwrap().0
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[allow(clippy::too_many_lines)] // one story, end to end
async fn an_equivocating_validator_is_caught_slashed_and_removed_at_the_boundary() {
    let cluster = Cluster::exchange_v5(5, "evidence", BOND);
    let net = &cluster.net;
    let rogue_id = net.id(ROGUE);

    // Node 0 alone: no quorum, so the evidence cannot commit yet.
    let mut alone = cluster.start(0).await;
    let rogue = bare(&cluster, ROGUE).await;
    let view = Round::new(7);
    let block = |b: u8| BlockId::new(Digest::new([b; 32]));
    let votes = [1u8, 2].map(|b| net.vote(ROGUE, view, block(b)));
    // First a vote in its name that it never signed, which the node must
    // not let hide the genuine pair; and validator 1's genuine conflicting
    // votes, relayed by the rogue, which are not the rogue's to report.
    let mut forged = net.vote(ROGUE, view, block(9));
    forged.signature = votes[0].signature;
    let relayed = [3u8, 4].map(|b| net.vote(1, Round::new(9), block(b)));
    let sent = [forged, votes[0], votes[1], relayed[0], relayed[1]];
    let caught = async {
        loop {
            for vote in sent {
                let _ = rogue.broadcast(&ConsensusMsg::Vote(vote));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };
    let s = tokio::select! {
        s = alone.wait_for(WAIT, |s| s.evidence_held == 1) => s.unwrap(),
        () = caught => unreachable!(),
    };
    assert_eq!(s.evidence_detected, 1);
    assert_eq!(s.evidence_admitted, 1);
    assert_eq!(s.committed, Height::ZERO);
    // A second pair of the same kind changes nothing: one per offender.
    let more = [5u8, 6].map(|b| net.vote(ROGUE, Round::new(8), block(b)));
    for vote in more {
        let _ = rogue.broadcast(&ConsensusMsg::Vote(vote));
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(alone.status().evidence_detected, 1);
    alone.stop().await.unwrap();

    // D-218: persisted before it was acted on, and held again on restart.
    let held = cluster.store(0).evidence().unwrap();
    assert_eq!(held.len(), 1);
    assert_eq!(&held[0].0, rogue_id.as_bytes());
    let mut nodes = vec![cluster.start(0).await];
    nodes[0]
        .wait_for(WAIT, |s| s.evidence_held == 1)
        .await
        .unwrap();
    assert_eq!(
        nodes[0].status().evidence_detected,
        0,
        "reloaded, not caught again"
    );

    // Two more validators hear it by gossip alone: without a quorum
    // nothing commits, and only node 0 held it.
    for i in 1..3 {
        nodes.push(cluster.start(i).await);
    }
    for node in &mut nodes[1..] {
        let s = node
            .wait_for(WAIT, |s| s.evidence_held == 1)
            .await
            .unwrap_or_else(|s| panic!("{s:?}"));
        assert_eq!((s.evidence_admitted, s.evidence_detected), (1, 0));
    }
    // Anyone may submit evidence: known here; a forgery refused.
    let entry = &held[0].1;
    let (code, json) = submit(&nodes[1], entry).await;
    assert_eq!(
        (code, json["status"].as_str()),
        (200, Some("known")),
        "{json}"
    );
    let id = json["id"].as_str().unwrap().to_owned();
    assert_eq!(
        get(&nodes[1], &format!("/tx/{id}")).await.1["status"],
        "pending"
    );
    // A forged signature is refused off the loop; another epoch's set by
    // execution's checks.
    let mut forged = entry.clone();
    let last = forged.len() - 1;
    forged[last] ^= 1;
    let (code, json) = submit(&nodes[2], &forged).await;
    assert_eq!(code, 400, "{json}");
    let mut evidence: Evidence = decode_exact_with(&entry[1..], &net.wire()).unwrap();
    evidence.validators[0].voting_power = VotingPower::new(2);
    let (code, json) = submit(&nodes[2], &evidence.entry()).await;
    assert_eq!(code, 400, "{json}");
    assert!(
        json["error"].as_str().unwrap().contains("wrong-set"),
        "{json}"
    );
    nodes[2]
        .wait_for(WAIT, |s| s.evidence_refused == 1)
        .await
        .unwrap_or_else(|s| panic!("{s:?}"));

    // With a quorum, whoever leads proposes it; every node commits it,
    // the offender slashed 3 × 1/5 of its bond.
    nodes.push(cluster.start(3).await);
    for node in &mut nodes {
        node.wait_for(WAIT, |s| s.evidence_held == 0 && s.committed.get() > 0)
            .await
            .unwrap_or_else(|s| panic!("{s:?}"));
        let json = committed(node, &id).await;
        assert_eq!(json["receipt"]["outcome"], "slashed", "{json}");
        assert_eq!(json["receipt"]["slashed"], 6_000);
        assert_eq!(json["receipt"]["rate_ppb"], 600_000_000);
    }
    for node in &mut nodes {
        reach(node, 1_010).await;
    }
    rogue.shutdown().await;
    for node in nodes {
        node.stop().await.unwrap();
    }
    assert!(
        cluster.store(0).evidence().unwrap().is_empty(),
        "forgotten once committed"
    );

    // Caught: slashed 3 × 1/5 of its bond and burnt, removed from epoch 1.
    for i in 0..4 {
        let exec = cluster.replay(i, 1_010);
        let exchange = exec.exchange().unwrap();
        let caught = exchange.caught(&rogue_id).expect("caught");
        assert_eq!((caught.epoch, caught.power, caught.total), (0, 1, 5));
        assert_eq!(caught.rate_ppb, 600_000_000);
        assert_eq!(exchange.bonded(&rogue_id), BOND - 6_000);
        assert_eq!(exchange.burnt(STAKE), 6_000);
        let system = exec.system().unwrap();
        assert_eq!(system.epoch(), EpochNumber::new(1));
        assert_eq!(system.current().len(), 4);
        assert!(system.current().iter().all(|v| v.id != rogue_id));
    }
    assert_one_chain(&(0..4).map(|i| cluster.finalized(i)).collect::<Vec<_>>());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_refuses_a_state_claim_that_conflicts_with_one_it_signed() {
    let cluster = Cluster::exchange_v5(4, "claims", BOND);
    // Node 0's journal says it signed another root for height 20 of epoch
    // 0, commitment 1: as if its execution had changed since.
    cluster.start(0).await.stop().await.unwrap();
    {
        let mut store = cluster.store(0);
        let mut slot = [0u8; 17];
        slot[8..16].copy_from_slice(&20u64.to_be_bytes());
        slot[16] = 1;
        let other = StateClaim {
            height: Height::new(20),
            block_id: BlockId::new(Digest::new([9; 32])),
            commitment: 1,
            state_root: Digest::new([9; 32]),
            next_set_hash: None,
        };
        store
            .put_signed_claim(&slot, &other.to_canonical_bytes(), 0)
            .unwrap();
    }
    let mut nodes = Vec::new();
    for i in 0..4 {
        nodes.push(cluster.start(i).await);
    }
    for node in &mut nodes {
        reach(node, 60).await;
    }
    let s = nodes[0].status();
    assert_eq!(s.claims_refused, 1);
    assert!(!s.halted, "it still runs consensus and checks certificates");
    for node in &mut nodes {
        node.wait_for(WAIT, |s| s.certified >= 50)
            .await
            .unwrap_or_else(|s| panic!("{s:?}"));
    }
    for node in nodes {
        node.stop().await.unwrap();
    }
    // It journaled height 10's claims, then signed nothing after 20.
    let store = cluster.store(0);
    let claim = |h: u64, c: u8| {
        let mut slot = [0u8; 17];
        slot[8..16].copy_from_slice(&h.to_be_bytes());
        slot[16] = c;
        store.signed_claim(&slot).unwrap()
    };
    assert!(claim(10, 1).is_some() && claim(10, 2).is_some());
    assert!(claim(30, 1).is_none() && claim(30, 2).is_none());
}
