//! E6.4 part 2 in the node runtime: a key outside the set runs a follower
//! that pulls committed ranges, executes and serves reads (D-153); any node
//! that proves the chain may connect (D-170); and a set change moves a
//! follower into the set and a validator out of it at the boundary.

mod common;

use common::{Cluster, WAIT, assert_one_chain, reach};
use sagittarius_types::{EpochNumber, ValidatorEntry, ValidatorIdScheme, VotingPower};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_key_outside_the_set_follows_and_signs_nothing() {
    let cluster = Cluster::new(4, "follow");
    let mut nodes = Vec::new();
    for i in 0..4 {
        nodes.push(cluster.start(i).await);
    }
    for node in &mut nodes {
        reach(node, 10).await;
    }
    let outsider = Cluster::outsider(90, "follower");
    let mut follower = sagittarius_node::start(cluster.outsider_spec(&outsider))
        .await
        .expect("a follower starts");
    let target = nodes[0].status().committed.get() + 20;
    let s = reach(&mut follower, target).await;
    assert!(s.follower, "{s:?}");
    assert_eq!((s.proposals_sent, s.timeouts_sent), (0, 0));
    assert_eq!(s.last_voted.get(), 0);
    assert!(s.applied.get() >= target, "it executes what it follows");
    assert!(s.range_fetches > 0);
    // The validators carry on; the follower keeps pace.
    for node in &mut nodes {
        reach(node, target + 10).await;
    }
    reach(&mut follower, target + 10).await;
    follower.stop().await.unwrap();
    for node in nodes {
        node.stop().await.unwrap();
    }
    let mut chains: Vec<_> = (0..4).map(|i| cluster.finalized(i)).collect();
    chains.push(cluster.finalized_in(&outsider.dir.0));
    assert_one_chain(&chains);
}

/// A set change signed by the genesis validators replaces validator 3 by
/// an outsider from epoch 1: at the boundary the outsider starts
/// validating and validator 3 starts following, and the chain goes on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[allow(clippy::too_many_lines)] // one scenario across the boundary
async fn a_set_change_swaps_a_validator_and_a_follower_at_the_boundary() {
    let cluster = Cluster::v2(4, "swap");
    let outsider = Cluster::outsider(91, "joiner");
    let joiner = sagittarius_crypto::Blake3IdScheme.validator_id(&outsider.signer.public_key());
    let leaving = cluster.net.id(3);
    let mut next: Vec<ValidatorEntry> = cluster
        .net
        .entries()
        .into_iter()
        .filter(|e| e.id != leaving)
        .collect();
    next.push(ValidatorEntry {
        id: joiner,
        public_key: outsider.signer.public_key(),
        voting_power: VotingPower::new(1),
    });
    let change = cluster.net.set_change_entry(EpochNumber::ZERO, next);
    // D-173: submitted to one validator before the others run; it re-sends
    // its own entry until they hold it (D-176), and whoever leads first
    // proposes it.
    let first = cluster.start(1).await;
    let api = first.api_addr.expect("an API");
    let post = |entry: &[u8]| {
        let body = serde_json::json!({ "entry": sagittarius_node::api::hex(entry) });
        async move {
            sagittarius_node::client::request(
                api,
                "POST",
                "/set-change",
                Some(&body),
                std::time::Duration::from_secs(5),
            )
            .await
            .unwrap()
        }
    };
    let (code, body) = post(&change).await;
    assert_eq!(
        (code, body["status"].as_str()),
        (200, Some("accepted")),
        "{body}"
    );
    assert_eq!(body["next_epoch"], 1);
    // Nothing commits with one validator: the entry is still held.
    let (code, body) = post(&change).await;
    assert_eq!(
        (code, body["status"].as_str()),
        (200, Some("known")),
        "{body}"
    );
    // With two of four nothing commits either. Node 0 hears of it, and
    // after a restart, which empties its pool, hears of it again: node 1
    // re-sends its own entries.
    let mut zero = cluster.start(0).await;
    for round in 0..2 {
        zero.wait_for(WAIT, |s| s.set_changes_admitted == 1)
            .await
            .unwrap_or_else(|s| panic!("node 0 never heard of the change ({round}): {s:?}"));
        if round == 0 {
            zero.stop().await.unwrap();
            zero = cluster.start(0).await;
        }
    }
    // Re-sent copies of a held entry are known, not admitted again.
    tokio::time::sleep(std::time::Duration::from_millis(4_500)).await;
    assert_eq!(zero.status().set_changes_admitted, 1);
    let mut nodes = vec![zero, first];
    for i in 2..4 {
        nodes.push(cluster.start(i).await);
    }
    // Once a block carried it, the same entry is reported pending (D-176);
    // another valid change for the same epoch is refused.
    let validators = || async move {
        sagittarius_node::client::request(
            api,
            "GET",
            "/validators",
            None,
            std::time::Duration::from_secs(5),
        )
        .await
        .unwrap()
        .1
    };
    let deadline = tokio::time::Instant::now() + WAIT;
    while validators().await["pending"].is_null() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the change never became pending"
        );
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let (code, body) = post(&change).await;
    assert_eq!(
        (code, body["status"].as_str(), body["next_epoch"].as_u64()),
        (200, Some("pending"), Some(1)),
        "{body}"
    );
    let other = cluster
        .net
        .set_change_entry(EpochNumber::ZERO, cluster.net.entries());
    let (code, body) = post(&other).await;
    assert_eq!(
        (code, body["error"].as_str()),
        (400, Some("already-pending")),
        "{body}"
    );
    // Refused with execution's reason: too few signers, or not an entry.
    let mut short = change.clone();
    short.truncate(short.len() - 1);
    let (code, body) = post(&short).await;
    assert_eq!(
        (code, body["error"].as_str()),
        (400, Some("malformed")),
        "{body}"
    );
    let wrong = cluster
        .net
        .set_change_entry(EpochNumber::new(1), cluster.net.entries());
    let (code, body) = post(&wrong).await;
    assert_eq!(code, 400, "{body}");
    let mut joining = sagittarius_node::start(cluster.outsider_spec(&outsider))
        .await
        .expect("the outsider starts");
    let s = joining
        .wait_for(WAIT, |s| s.epoch == 1 && !s.follower)
        .await
        .unwrap_or_else(|s| panic!("the outsider never joined: {s:?}"));
    assert!(s.committed.get() >= 1_000, "{s:?}");
    let s = nodes[3]
        .wait_for(WAIT, |s| s.epoch == 1 && s.follower)
        .await
        .unwrap_or_else(|s| panic!("validator 3 never left: {s:?}"));
    assert!(s.committed.get() >= 1_000, "{s:?}");
    // Epoch 1 runs on validators 0 to 2 and the joiner, which proposes; the
    // leaver follows.
    let target = nodes[0].status().committed.get() + 30;
    for node in nodes.iter_mut().take(3) {
        reach(node, target).await;
    }
    let s = reach(&mut joining, target).await;
    assert!(s.proposals_sent > 0, "{s:?}");
    let s = reach(&mut nodes[3], target).await;
    assert!(s.follower, "{s:?}");
    // D-173: the executed epoch's set, in set order.
    let (code, body) = sagittarius_node::client::request(
        api,
        "GET",
        "/validators",
        None,
        std::time::Duration::from_secs(5),
    )
    .await
    .unwrap();
    assert_eq!((code, body["epoch"].as_u64()), (200, Some(1)), "{body}");
    let ids: Vec<&str> = body["validators"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["id"].as_str().unwrap())
        .collect();
    let joiner_hex = sagittarius_node::api::hex(joiner.as_bytes());
    let leaving_hex = sagittarius_node::api::hex(leaving.as_bytes());
    assert!(ids.contains(&joiner_hex.as_str()) && !ids.contains(&leaving_hex.as_str()));
    assert!(ids.windows(2).all(|w| w[0] < w[1]), "set order");
    assert!(body["pending"].is_null());
    // `/status` reports the epoch and the role.
    for (node, follower) in [(&nodes[1], false), (&nodes[3], true)] {
        let (code, body) = sagittarius_node::client::request(
            node.api_addr.expect("an API"),
            "GET",
            "/status",
            None,
            std::time::Duration::from_secs(5),
        )
        .await
        .unwrap();
        assert_eq!(code, 200);
        assert_eq!(body["epoch"].as_u64(), Some(1), "{body}");
        assert_eq!(body["follower"].as_bool(), Some(follower), "{body}");
        assert!(body["proposals_sent"].is_u64(), "{body}");
    }

    // D-170: a stranger's message of epoch 0 gets no answer; only a member
    // of epoch 0 is told that it closed (D-172).
    let stranger = sagittarius_testkit::signer(93);
    let keys = sagittarius_network::NoiseKeys::generate().unwrap();
    let local = sagittarius_network::Local {
        context: *cluster.net.context(),
        keys: keys.clone(),
        identity: sagittarius_network::Identity::sign(
            &stranger,
            cluster.net.context(),
            &keys.public,
        ),
        limits: sagittarius_network::FrameLimits::new(cluster.net.wire()),
    };
    let stranger_id = sagittarius_crypto::Blake3IdScheme.validator_id(&stranger.public_key());
    let mut config = sagittarius_network::Config::new(stranger_id, common::any_port());
    config
        .peers
        .insert(cluster.net.id(0), cluster.addrs[&cluster.net.id(0)]);
    let (bare, mut inbox) = sagittarius_network::Transport::start(local, config)
        .await
        .unwrap();
    let statement = sagittarius_types::TimeoutStatement {
        context: *cluster.net.context(),
        epoch: EpochNumber::ZERO,
        view: sagittarius_types::Round::new(5),
    };
    let timeout = sagittarius_types::TimeoutMsg {
        timeout: sagittarius_types::Timeout {
            epoch: EpochNumber::ZERO,
            view: sagittarius_types::Round::new(5),
            sender: stranger_id,
            signature: sagittarius_types::Statement::sign_with(&statement, &stranger),
        },
        high_qc: sagittarius_types::ParentCertificate::Genesis,
    };
    for _ in 0..20 {
        let _ = bare.send(
            &cluster.net.id(0),
            &sagittarius_types::ConsensusMsg::Timeout(timeout.clone()),
        );
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    let reply = tokio::time::timeout(std::time::Duration::from_millis(300), inbox.recv()).await;
    assert!(
        !matches!(reply, Ok(Some(ref m)) if matches!(m.msg, sagittarius_types::ConsensusMsg::NewView(_))),
        "{reply:?}"
    );
    // D-173: a gossiped set change is checked as one from an operator: the
    // epoch 0 change is refused in epoch 1, by anyone who sends it.
    let refused = nodes[0].status().set_changes_refused;
    let held = nodes[0].status().set_changes_admitted;
    let decoded = sagittarius_types::decode_exact::<sagittarius_types::SetChange>(
        &change[1..],
        sagittarius_types::DecodeLimits::new(0, 0),
    )
    .unwrap();
    bare.send(
        &cluster.net.id(0),
        &sagittarius_types::ConsensusMsg::SetChange(decoded),
    )
    .unwrap();
    let s = nodes[0]
        .wait_for(WAIT, |s| s.set_changes_refused > refused)
        .await
        .unwrap_or_else(|s| panic!("the gossiped change was not refused: {s:?}"));
    assert_eq!(s.set_changes_admitted, held);
    bare.shutdown().await;

    // D-206: every node holds epoch 0's link, the joiner too, though the
    // range it followed to the boundary may have come before the
    // certificate formed, and the closing set's votes went to that set.
    for node in nodes.iter().chain([&joining]) {
        wait_for_link(node, 0).await;
    }
    // A joiner that lacks it (here, forgotten while stopped) asks a peer
    // for the boundary's range, which carries the certificate, as it
    // starts: with validators 1 and 2 stopped too nothing finalizes, so no
    // later boundary prompts it.
    joining.stop().await.unwrap();
    for node in [nodes.remove(2), nodes.remove(1)] {
        node.stop().await.unwrap();
    }
    cluster.forget_certificates_in(&outsider.dir.0, 1_000);
    let joining = sagittarius_node::start(cluster.outsider_spec(&outsider))
        .await
        .expect("the outsider restarts");
    let stalled = nodes[0].status().committed;
    wait_for_link(&joining, 0).await;
    let s = joining.status();
    assert!(s.link_fetches > 0 && s.epoch == 1, "{s:?}");
    assert_eq!(nodes[0].status().committed, stalled, "nothing finalized");

    joining.stop().await.unwrap();
    for node in nodes {
        node.stop().await.unwrap();
    }
    let mut chains: Vec<_> = (0..4).map(|i| cluster.finalized(i)).collect();
    chains.push(cluster.finalized_in(&outsider.dir.0));
    assert_one_chain(&chains);
}

/// D-171, D-206: waits until `node` serves epoch `epoch`'s link, and its
/// boundary certificate.
async fn wait_for_link(node: &sagittarius_node::NodeHandle, epoch: u64) {
    let api = node.api_addr.expect("an API");
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let (code, body) = sagittarius_node::client::request(
            api,
            "GET",
            &format!("/epochs?from={epoch}"),
            None,
            std::time::Duration::from_secs(5),
        )
        .await
        .unwrap();
        let (cert, _) = sagittarius_node::client::request(
            api,
            "GET",
            &format!("/certificate/{}", (epoch + 1) * 1_000),
            None,
            std::time::Duration::from_secs(5),
        )
        .await
        .unwrap();
        if code == 200 && body["links"][0]["epoch"].as_u64() == Some(epoch) && cert == 200 {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "no link for epoch {epoch}: {code} {body}, certificate {cert}, {:?}",
            node.status()
        );
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}

/// D-171: a node far behind syncs from a certified checkpoint in a later
/// epoch, proving that epoch's set from genesis with the boundary
/// certificate at 1,000, then follows.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_checkpoint_in_a_later_epoch_is_proven_from_genesis() {
    let mut cluster = Cluster::v2(4, "later");
    cluster.checkpoint_every = 500;
    let mut nodes = Vec::new();
    for i in 0..4 {
        nodes.push(cluster.start(i).await);
    }
    for node in &mut nodes {
        let s = reach(node, 1_520).await;
        assert_eq!(s.epoch, 1);
    }
    let outsider = Cluster::outsider(92, "late");
    let mut late = sagittarius_node::start(cluster.outsider_spec(&outsider))
        .await
        .expect("the late node starts");
    let s = late.wait_for(WAIT, |s| s.started).await.expect("started");
    assert!(s.synced_from >= 1_500, "{s:?}");
    assert_eq!(s.synced_from % 500, 0);
    // Inside an epoch, or at a boundary and so in the next one.
    assert_eq!(s.epoch, s.synced_from / 1_000, "{s:?}");
    let target = nodes[0].status().committed.get() + 10;
    let s = reach(&mut late, target).await;
    // It restored the checkpoint and replayed only the range above it.
    assert!(s.follower && s.checkpoint == s.synced_from, "{s:?}");
    assert!(s.replayed < 100, "{s:?}");
    // D-177: committed ranges carried the validators' state certificates;
    // the follower checked each against its own root and stored it.
    let s = late
        .wait_for(WAIT, |s| s.certified + 30 >= target && s.state_certs >= 2)
        .await
        .unwrap_or_else(|s| panic!("the follower has no recent certificate: {s:?}"));
    assert_eq!(s.certificates_refused, 0);
    // So a node that reaches only the follower syncs from its checkpoint,
    // proven from genesis, and follows it.
    let second = Cluster::outsider(93, "via-follower");
    let mut spec = cluster.outsider_spec(&second);
    spec.peers = std::iter::once((
        sagittarius_crypto::Blake3IdScheme.validator_id(&outsider.signer.public_key()),
        outsider.addr,
    ))
    .collect();
    let mut via = sagittarius_node::start(spec)
        .await
        .expect("the second late node starts");
    let s = via.wait_for(WAIT, |s| s.started).await.expect("started");
    assert!(s.synced_from >= 1_500, "{s:?}");
    let target = nodes[0].status().committed.get() + 10;
    let s = reach(&mut via, target).await;
    assert!(s.follower, "{s:?}");
    via.stop().await.unwrap();
    let held = late.status();
    late.stop().await.unwrap();
    // Every certified height it followed, including those whose
    // certificate formed after it took the block (D-177's lookback).
    let heights = cluster.certified_in(&outsider.dir.0);
    let wanted: Vec<u64> = (held.synced_from + 10..=held.certified)
        .step_by(10)
        .collect();
    assert!(
        wanted.iter().all(|h| heights.contains(h)),
        "missing {:?}",
        wanted
            .iter()
            .filter(|h| !heights.contains(h))
            .collect::<Vec<_>>()
    );
    for node in nodes {
        node.stop().await.unwrap();
    }
}

/// D-177: certificates in a committed range are untrusted. A follower that
/// reaches the chain only through a peer that relays validator 0's ranges
/// with every certificate's signatures tampered still follows, but stores
/// none of them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_follower_refuses_forged_certificates() {
    let cluster = Cluster::v2(4, "forged");
    let mut nodes = Vec::new();
    for i in 0..4 {
        nodes.push(cluster.start(i).await);
    }
    for node in &mut nodes {
        reach(node, 30).await;
    }
    // The relay: a key outside the set, dialing validator 0.
    let relay = sagittarius_testkit::signer(94);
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
    let outsider = Cluster::outsider(95, "forged-follower");
    let follower_id =
        sagittarius_crypto::Blake3IdScheme.validator_id(&outsider.signer.public_key());
    let mut spec = cluster.outsider_spec(&outsider);
    spec.peers = std::iter::once((relay_id, relay_addr)).collect();
    let mut follower = sagittarius_node::start(spec)
        .await
        .expect("the follower starts");
    let forwarded = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let count = std::sync::Arc::clone(&forwarded);
    let relaying = tokio::spawn(async move {
        use sagittarius_types::ConsensusMsg;
        while let Some(inbound) = inbox.recv().await {
            match inbound.msg {
                ConsensusMsg::SyncRequest(request) if inbound.from == follower_id => {
                    let _ = bare.send(&zero, &ConsensusMsg::SyncRequest(request));
                }
                ConsensusMsg::SyncResponse(mut response) if inbound.from == zero => {
                    for cert in &mut response.certificates {
                        let sagittarius_types::CertificateProof::Individual(signatures) =
                            &mut cert.proof;
                        for s in signatures.iter_mut() {
                            let mut bytes = *s.as_bytes();
                            bytes[0] ^= 1;
                            *s = sagittarius_types::SignatureBytes::new(bytes);
                        }
                        count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    }
                    let _ = bare.send(&follower_id, &ConsensusMsg::SyncResponse(response));
                }
                _ => {}
            }
        }
        bare
    });
    let target = nodes[0].status().committed.get() + 40;
    let s = reach(&mut follower, target).await;
    assert!(s.follower, "{s:?}");
    assert!(
        forwarded.load(std::sync::atomic::Ordering::Relaxed) > 0,
        "certificates passed through the relay"
    );
    assert!(s.certificates_refused > 0, "{s:?}");
    assert_eq!((s.state_certs, s.certified), (0, 0), "{s:?}");
    follower.stop().await.unwrap();
    for node in nodes {
        node.stop().await.unwrap();
    }
    relaying.abort();
}

/// D-127 at the node: a node whose own state root differs from a valid
/// certificate stops, and says so. A relay hands a follower committed ranges
/// in which every certificate is replaced by one the genesis validators
/// signed over another root (the test holds their keys); the follower
/// executes the same blocks, finds its root differs, and stops with the
/// error and `halted` set, while the validators carry on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_whose_root_differs_from_a_certificate_stops() {
    use sagittarius_types::{CertificateProof, ConsensusMsg, Digest, StateVote};
    let cluster = Cluster::v2(4, "diverge");
    let mut nodes = Vec::new();
    for i in 0..4 {
        nodes.push(cluster.start(i).await);
    }
    for node in &mut nodes {
        reach(node, 30).await;
    }
    let relay = sagittarius_testkit::signer(96);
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
    let outsider = Cluster::outsider(97, "diverge-follower");
    let follower_id =
        sagittarius_crypto::Blake3IdScheme.validator_id(&outsider.signer.public_key());
    let mut spec = cluster.outsider_spec(&outsider);
    spec.peers = std::iter::once((relay_id, relay_addr)).collect();
    let mut follower = sagittarius_node::start(spec)
        .await
        .expect("the follower starts");
    let net = &cluster.net;
    let certs = net.cert_verifier();
    let mut replaced = 0u64;
    let relaying = async {
        while let Some(inbound) = inbox.recv().await {
            match inbound.msg {
                ConsensusMsg::SyncRequest(request) if inbound.from == follower_id => {
                    let _ = bare.send(&zero, &ConsensusMsg::SyncRequest(request));
                }
                ConsensusMsg::SyncResponse(mut response) if inbound.from == zero => {
                    for cert in &mut response.certificates {
                        // Epoch 0 only (the genesis set signs it); a 1,000
                        // block epoch is far longer than this test.
                        assert_eq!(cert.epoch, EpochNumber::ZERO);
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
                        assert!(matches!(cert.proof, CertificateProof::Individual(_)));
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
    assert!(s.halted, "the status says why it stopped: {s:?}");
    assert!(replaced > 0, "certificates were replaced on the way");
    let why = follower.stop().await.expect_err("it stopped on an error");
    assert!(
        why.to_string().contains("differs from its certificate"),
        "{why}"
    );
    // The validators are not affected: they keep committing.
    let target = nodes[0].status().committed.get() + 10;
    for node in &mut nodes {
        let s = reach(node, target).await;
        assert!(!s.halted, "{s:?}");
    }
    for node in nodes {
        node.stop().await.unwrap();
    }
}
