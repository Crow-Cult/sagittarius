//! D-146 end to end: transactions in a proposal are checked only once the
//! block tree accepts it, and a peer whose gossip carries a transaction that
//! does not verify is ignored for a minute.

mod common;

use std::time::Duration;

use common::{Cluster, WAIT, reach};
use sagittarius_network::{Config, FrameLimits, Identity, Local, Transport};
use sagittarius_testkit::signer;
use sagittarius_types::{ConsensusMsg, Encode, Payload, Transaction};

/// Client `seed`'s transaction `nonce`; with `forged`, its body is changed
/// after signing, so the signature does not verify.
fn tx(cluster: &Cluster, seed: u8, nonce: u64, forged: bool) -> Vec<u8> {
    let mut tx = Transaction::sign(&signer(seed), cluster.net.context(), nonce, vec![1; 64]);
    if forged {
        tx.body = vec![2; 64];
    }
    tx.to_canonical_bytes()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn junk_proposals_cost_no_signature_checks_and_faulty_gossip_mutes_its_peer() {
    let cluster = Cluster::new(4, "rogue-gossip");
    let mut nodes = Vec::new();
    for i in 0..3 {
        nodes.push(cluster.start(i).await);
    }
    // Validator 3 runs a bare transport.
    let net = &cluster.net;
    let keys = &cluster.keys[3];
    let local = Local {
        context: *net.context(),
        set: net.set().clone(),
        keys: keys.clone(),
        identity: Identity::sign(net.signer(3), net.context(), &keys.public),
        limits: FrameLimits::new(*net.genesis().limits()),
    };
    let mut config = Config::new(net.id(3), cluster.addrs[&net.id(3)]);
    config.peers = cluster.addrs.clone();
    config.backoff_min = Duration::from_millis(10);
    let (rogue, _inbox) = Transport::start(local, config).await.unwrap();
    for node in &mut nodes {
        reach(node, 3).await;
    }

    // Proposals the tree refuses (the payload does not match the header),
    // each carrying 2,000 transactions whose signatures do not verify:
    // checked before D-146, about 40 ms of CPU each on every node.
    let junk: Vec<Vec<u8>> = (0..2_000).map(|n| tx(&cluster, 7, n, true)).collect();
    let before: Vec<u64> = nodes.iter().map(|n| n.status().signature_checks).collect();
    for _ in 0..20 {
        let mut block = net.chain(1)[0].to_block();
        block.payload = Payload {
            transactions: junk.clone(),
        };
        let proposal = net.proposal(block, None);
        let _ = rogue.broadcast(&ConsensusMsg::Proposal(Box::new(proposal)));
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    tokio::time::sleep(Duration::from_secs(2)).await;
    for (node, before) in nodes.iter().zip(&before) {
        let checks = node.status().signature_checks - before;
        assert!(
            checks < 2_000,
            "{checks} signature checks for junk proposals"
        );
    }

    // Gossip with one transaction that does not verify: dropped whole, and
    // the peer muted; its next, valid gossip is dropped unchecked.
    let mixed = vec![tx(&cluster, 100, 0, false), tx(&cluster, 101, 0, true)];
    let _ = rogue.broadcast(&ConsensusMsg::Transactions(Payload {
        transactions: mixed,
    }));
    for node in &mut nodes {
        node.wait_for(WAIT, |s| s.gossip_mutes >= 1)
            .await
            .unwrap_or_else(|s| panic!("{s:?}"));
    }
    let valid = vec![tx(&cluster, 102, 0, false)];
    let _ = rogue.broadcast(&ConsensusMsg::Transactions(Payload {
        transactions: valid,
    }));
    for node in &mut nodes {
        let s = node
            .wait_for(WAIT, |s| s.gossip_dropped >= 2)
            .await
            .unwrap_or_else(|s| panic!("{s:?}"));
        assert_eq!(s.gossip_bad_entries, 1);
        assert_eq!(s.gossip_mutes, 1);
        assert_eq!(s.txs_gossiped_in, 0, "nothing from the faulty peer");
        assert_eq!(s.mempool_txs, 0);
    }
    rogue.shutdown().await;
    for node in nodes {
        node.stop().await.unwrap();
    }
}
