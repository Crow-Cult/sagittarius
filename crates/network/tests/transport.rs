//! E4.1 over loopback TCP: authenticated delivery, ordering, large frames,
//! refusal of impostors and other chains, protocol errors, queues that
//! outlive sessions, reconnects, and per-peer inbound lanes.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::time::Duration;

use sagittarius_network::channel::{self, NoiseKeys};
use sagittarius_network::{Config, FrameLimits, Identity, Inbound, Local, SendError, Transport};
use sagittarius_testkit::TestNetwork;
use sagittarius_types::{
    BlockId, ConsensusMsg, Digest, ParentCertificate, Payload, Round, Signer, ValidatorId,
};
use tokio::sync::mpsc;

const WAIT: Duration = Duration::from_secs(10);

fn local(net: &TestNetwork, index: usize, keys: &NoiseKeys) -> Local {
    local_with(net, net.signer(index), keys)
}

fn local_with(net: &TestNetwork, signer: &dyn Signer, keys: &NoiseKeys) -> Local {
    Local {
        context: *net.context(),
        set: net.set().clone(),
        keys: keys.clone(),
        identity: Identity::sign(signer, net.context(), &keys.public),
        limits: FrameLimits::new(*net.genesis().limits()),
    }
}

fn any_port() -> SocketAddr {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap()
}

fn vote(net: &TestNetwork, from: usize, n: u64) -> ConsensusMsg {
    ConsensusMsg::Vote(net.vote(from, Round::new(n), BlockId::new(Digest::new([1; 32]))))
}

fn view_of(msg: &ConsensusMsg) -> u64 {
    match msg {
        ConsensusMsg::Vote(v) => v.view.get(),
        other => panic!("{other:?}"),
    }
}

struct Node {
    index: usize,
    id: ValidatorId,
    transport: Transport,
    inbox: mpsc::Receiver<Inbound>,
}

/// Starts every validator on loopback with the given per-node tweak.
async fn mesh(net: &TestNetwork, tweak: impl Fn(&mut Config)) -> Vec<Node> {
    let addrs: BTreeMap<ValidatorId, SocketAddr> =
        (0..net.len()).map(|i| (net.id(i), any_port())).collect();
    let mut nodes = Vec::new();
    for i in 0..net.len() {
        let keys = NoiseKeys::generate().unwrap();
        let mut config = Config::new(net.id(i), addrs[&net.id(i)]);
        config.peers = addrs.clone();
        config.backoff_min = Duration::from_millis(10);
        config.backoff_max = Duration::from_millis(200);
        tweak(&mut config);
        let (transport, inbox) = Transport::start(local(net, i, &keys), config)
            .await
            .unwrap();
        nodes.push(Node {
            index: i,
            id: net.id(i),
            transport,
            inbox,
        });
    }
    nodes
}

async fn recv(inbox: &mut mpsc::Receiver<Inbound>) -> Inbound {
    tokio::time::timeout(WAIT, inbox.recv())
        .await
        .expect("a message in time")
        .expect("open inbox")
}

#[tokio::test]
async fn a_mesh_delivers_every_message_in_order_from_authenticated_senders() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let mut nodes = mesh(&net, |_| {}).await;
    for n in &nodes {
        for k in 1..=50 {
            assert_eq!(n.transport.broadcast(&vote(&net, n.index, k)), Ok(0));
        }
    }
    for n in &mut nodes {
        let mut last: BTreeMap<ValidatorId, u64> = BTreeMap::new();
        for _ in 0..150 {
            let m = recv(&mut n.inbox).await;
            assert_ne!(m.from, n.id);
            // The transport-authenticated sender is the vote's signer.
            let ConsensusMsg::Vote(v) = &m.msg else {
                panic!()
            };
            assert_eq!(v.voter, m.from);
            let k = view_of(&m.msg);
            assert_eq!(k, last.get(&m.from).copied().unwrap_or(0) + 1, "in order");
            last.insert(m.from, k);
        }
        assert!(last.values().all(|&k| k == 50));
    }
    for n in &nodes {
        for other in &nodes {
            if other.id != n.id {
                let s = n.transport.stats(&other.id).unwrap();
                assert!(
                    s.connected && s.sessions == 1 && s.sent == 50 && s.received == 50,
                    "{s:?}"
                );
            }
        }
    }
    for n in nodes {
        n.transport.shutdown().await;
    }
}

#[tokio::test]
async fn a_multi_megabyte_proposal_crosses_many_noise_messages() {
    let net = TestNetwork::new(&[1, 1]);
    let mut nodes = mesh(&net, |_| {}).await;
    let limits = net.genesis().limits();
    let entry = vec![9u8; usize::try_from(limits.max_tx_bytes).unwrap() - 16];
    let payload = Payload::new(vec![entry; 48]); // about 3 MiB
    let block = net.block(
        &net.genesis_parent(),
        ParentCertificate::Genesis,
        Round::new(1),
        payload,
    );
    let leader = (0..2)
        .find(|&i| net.id(i) == block.header.proposer)
        .unwrap();
    let msg = ConsensusMsg::Proposal(Box::new(net.proposal(block, None)));
    let (sender, receiver) = if leader == 0 { (0, 1) } else { (1, 0) };
    nodes[sender]
        .transport
        .send(&net.id(receiver), &msg)
        .unwrap();
    let got = recv(&mut nodes[receiver].inbox).await;
    assert_eq!(got.msg, msg);
    for n in nodes {
        n.transport.shutdown().await;
    }
}

/// A dialer that is not who it claims, or is on another chain, never gets a
/// message through; nor does a validator that should have been dialed.
#[tokio::test]
async fn impostors_other_chains_and_wrong_dialers_are_refused() {
    let net = TestNetwork::new(&[1, 1, 1]);
    // The node with the highest ID only accepts.
    let top = (0..3).max_by_key(|&i| net.id(i)).unwrap();
    let bottom = (0..3).min_by_key(|&i| net.id(i)).unwrap();
    let keys = NoiseKeys::generate().unwrap();
    let mut config = Config::new(net.id(top), any_port());
    config.handshake_timeout = Duration::from_secs(2);
    let (target, mut inbox) = Transport::start(local(&net, top, &keys), config)
        .await
        .unwrap();
    let addr = target.local_addr();
    let attempt = |l: Local, expect: ValidatorId| async move {
        let stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        channel::initiate(stream, &l, expect).await
    };

    // An outsider key with its own identity.
    let outsider = sagittarius_testkit::signer(99);
    let k = NoiseKeys::generate().unwrap();
    let _ = attempt(local_with(&net, &outsider, &k), net.id(top)).await;
    // A validator's identity replayed with another Noise key.
    let stolen = NoiseKeys::generate().unwrap();
    let mut l = local(&net, bottom, &NoiseKeys::generate().unwrap());
    l.keys = stolen;
    let _ = attempt(l, net.id(top)).await;
    // The right validator on another chain.
    let other = TestNetwork::new(&[1, 1, 2]);
    let k = NoiseKeys::generate().unwrap();
    assert!(
        attempt(local(&other, bottom, &k), net.id(top))
            .await
            .is_err()
    );

    // The dialer side also refuses a responder that is not the validator
    // it meant to reach.
    let k = NoiseKeys::generate().unwrap();
    let wrong = attempt(local(&net, bottom, &k), net.id(bottom)).await;
    assert!(matches!(
        wrong,
        Err(sagittarius_network::ChannelError::WrongPeer(_))
    ));

    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(target.refused(), 4, "every attempt was refused");
    assert!(inbox.try_recv().is_err(), "nothing was delivered");
    target.shutdown().await;
}

/// The higher validator may not dial the lower one (D-77).
#[tokio::test]
async fn only_the_lower_id_dials() {
    let net = TestNetwork::new(&[1, 1]);
    let (lo, hi) = if net.id(0) < net.id(1) {
        (0, 1)
    } else {
        (1, 0)
    };
    let keys = NoiseKeys::generate().unwrap();
    let (low, mut inbox) =
        Transport::start(local(&net, lo, &keys), Config::new(net.id(lo), any_port()))
            .await
            .unwrap();
    let stream = tokio::net::TcpStream::connect(low.local_addr())
        .await
        .unwrap();
    let k = NoiseKeys::generate().unwrap();
    let session = channel::initiate(stream, &local(&net, hi, &k), net.id(lo)).await;
    if let Ok(mut s) = session {
        let _ = s
            .writer
            .send(&sagittarius_network::frame::encode(&vote(&net, hi, 1)))
            .await;
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(low.refused(), 1);
    assert!(inbox.try_recv().is_err());
    low.shutdown().await;
}

#[tokio::test]
async fn oversized_and_garbage_frames_close_the_session() {
    let net = TestNetwork::new(&[1, 1]);
    let (lo, hi) = if net.id(0) < net.id(1) {
        (0, 1)
    } else {
        (1, 0)
    };
    let keys = NoiseKeys::generate().unwrap();
    let (high, mut inbox) =
        Transport::start(local(&net, hi, &keys), Config::new(net.id(hi), any_port()))
            .await
            .unwrap();
    for bad in [
        // A vote frame claiming 1 MiB.
        [&(1u32 << 20).to_be_bytes()[..], &[1]].concat(),
        // An unknown tag.
        [&10u32.to_be_bytes()[..], &[42; 10]].concat(),
        // A short, undecodable vote.
        [&3u32.to_be_bytes()[..], &[1, 2, 3]].concat(),
    ] {
        let stream = tokio::net::TcpStream::connect(high.local_addr())
            .await
            .unwrap();
        let k = NoiseKeys::generate().unwrap();
        let mut s = channel::initiate(stream, &local(&net, lo, &k), net.id(hi))
            .await
            .unwrap();
        s.writer
            .send(&sagittarius_network::frame::encode(&vote(&net, lo, 1)))
            .await
            .unwrap();
        assert_eq!(view_of(&recv(&mut inbox).await.msg), 1);
        s.writer.send(&bad).await.unwrap();
        // The receiver hangs up: reads end.
        let closed = tokio::time::timeout(WAIT, s.reader.next()).await.unwrap();
        assert!(closed.is_err());
    }
    let stats = high.stats(&net.id(lo)).unwrap();
    assert_eq!(stats.protocol_errors, 3, "{stats:?}");
    high.shutdown().await;
}

/// Frames queued while the peer is down go out when it comes up; beyond the
/// queue bound they are dropped and counted (D-58, D-77).
#[tokio::test]
async fn queues_outlive_sessions_and_overflow_is_counted() {
    let net = TestNetwork::new(&[1, 1]);
    let (lo, hi) = if net.id(0) < net.id(1) {
        (0, 1)
    } else {
        (1, 0)
    };
    let high_addr = any_port();
    let keys = NoiseKeys::generate().unwrap();
    let mut config = Config::new(net.id(lo), any_port());
    config.peers.insert(net.id(hi), high_addr);
    config.queue = 8;
    config.backoff_min = Duration::from_millis(10);
    config.backoff_max = Duration::from_millis(100);
    let (low, _inbox) = Transport::start(local(&net, lo, &keys), config)
        .await
        .unwrap();
    let results: Vec<_> = (1..=12)
        .map(|k| low.send(&net.id(hi), &vote(&net, lo, k)))
        .collect();
    // The peer task may already hold one frame for the next session.
    let full = results
        .iter()
        .filter(|r| **r == Err(SendError::Full))
        .count();
    assert!((3..=4).contains(&full), "{results:?}");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let before = low.stats(&net.id(hi)).unwrap();
    assert!(!before.connected && before.failures >= 2, "{before:?}");
    assert_eq!(usize::try_from(before.dropped).unwrap(), full);

    let k = NoiseKeys::generate().unwrap();
    let (high, mut inbox) =
        Transport::start(local(&net, hi, &k), Config::new(net.id(hi), high_addr))
            .await
            .unwrap();
    let delivered = 12 - full;
    for k in 1..=delivered as u64 {
        assert_eq!(view_of(&recv(&mut inbox).await.msg), k);
    }
    // The peer restarts with a new Noise key; the dialer reconnects and the
    // next messages arrive on the new session.
    high.shutdown().await;
    let k2 = NoiseKeys::generate().unwrap();
    let (high, mut inbox) =
        Transport::start(local(&net, hi, &k2), Config::new(net.id(hi), high_addr))
            .await
            .unwrap();
    let mut got = None;
    for k in 100..200u64 {
        let _ = low.send(&net.id(hi), &vote(&net, lo, k));
        if let Ok(Some(m)) = tokio::time::timeout(Duration::from_millis(50), inbox.recv()).await {
            got = Some(view_of(&m.msg));
            break;
        }
    }
    assert!(got.is_some(), "messages flow after the restart");
    assert!(low.stats(&net.id(hi)).unwrap().sessions >= 2);
    low.shutdown().await;
    high.shutdown().await;
}

/// A peer whose lane is full is paused; others still get through.
#[tokio::test]
async fn a_full_lane_pauses_only_its_peer() {
    let net = TestNetwork::new(&[1, 1, 1]);
    let target = (0..3).max_by_key(|&i| net.id(i)).unwrap();
    let mut nodes = mesh(&net, |c| c.lane = 4).await;
    let others: Vec<usize> = (0..3).filter(|&i| i != target).collect();
    let (flooder, quiet) = (others[0], others[1]);
    for k in 1..=100 {
        let _ = nodes[flooder]
            .transport
            .send(&net.id(target), &vote(&net, flooder, k));
    }
    let mut held = Vec::new();
    for _ in 0..4 {
        let m = recv(&mut nodes[target].inbox).await;
        assert_eq!(m.from, net.id(flooder));
        held.push(m);
    }
    nodes[quiet]
        .transport
        .send(&net.id(target), &vote(&net, quiet, 7))
        .unwrap();
    let quiet_msg = recv(&mut nodes[target].inbox).await;
    assert_eq!(
        quiet_msg.from,
        net.id(quiet),
        "the quiet peer is not behind the flood"
    );
    drop(held);
    drop(quiet_msg);
    for k in 5..=100u64 {
        let m = recv(&mut nodes[target].inbox).await;
        assert_eq!((m.from, view_of(&m.msg)), (net.id(flooder), k));
    }
    for n in nodes {
        n.transport.shutdown().await;
    }
}
