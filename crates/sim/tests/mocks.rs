//! E3.2 with the real reducer: the fault timeline and GST, seeded clients
//! and bounded transaction queues, and crashes at journal and block-store
//! boundaries (D-50, D-53, D-57, D-58, D-59).

use sagittarius_sim::scenarios::{
    ClientConfig, Clients, ConsensusNode, Setup, TxKind, Violation, check, overflow_violations,
    run_fixture,
};
use sagittarius_sim::{Cluster, FixedDelay, Network, Phase, Rng, Stop, Timeline};
use sagittarius_testkit::mocks::JournalFault;
use sagittarius_types::{ConsensusMsg, Timing, Transaction};

type Sim<'a, Net> = Cluster<ConsensusNode<'a>, Net>;

/// Short timers (Δ = 20 ms), so view changes take tens of milliseconds.
const FAST: Timing = Timing {
    delta_ms: 20,
    base_ms: 100,
    cap_ms: 2_000,
};

fn start_all<Net: Network<ConsensusMsg>>(c: &mut Sim<'_, Net>) {
    for i in 0..c.len() {
        c.start(i);
    }
}

fn heights<Net: Network<ConsensusMsg>>(c: &Sim<'_, Net>) -> Vec<usize> {
    c.nodes().map(|n| n.ledger.len()).collect()
}

fn reach<Net: Network<ConsensusMsg>>(c: &mut Sim<'_, Net>, until: u64, height: usize) -> Stop {
    c.run_while(until, |c| c.nodes().all(|n| n.ledger.len() >= height))
}

#[test]
fn a_split_without_quorum_stalls_and_progress_resumes_after_gst() {
    let setup = Setup::new(&[1, 1, 1, 1]);
    let parts = setup.parts();
    let timeline = Timeline::synchronous(20)
        .then("0..2000 partition=0,1|2,3".parse().unwrap())
        .then("2000..3000 loss=300 dup=200 delay=1..120".parse().unwrap());
    let gst = timeline.gst().unwrap();
    let mut c = parts.cluster(timeline, 5);
    start_all(&mut c);
    c.run_until(gst - 1);
    assert_eq!(heights(&c), [0, 0, 0, 0], "no quorum, no commit");
    let stats = c.net_stats();
    assert!(stats.lost > 0 && stats.duplicated > 0, "{stats:?}");
    assert_eq!(reach(&mut c, 60_000, 10), Stop::Done, "{:?}", heights(&c));
    assert!(check(&c).is_empty(), "{:?}", check(&c));
    assert!(overflow_violations(&c, gst).is_empty());
}

#[test]
fn an_isolated_minority_catches_up_after_the_partition_heals() {
    let setup = Setup::with_timing(&[1, 1, 1, 1], FAST);
    let parts = setup.parts();
    let timeline = Timeline::synchronous(15).then("0..3000 partition=3".parse().unwrap());
    let mut c = parts.cluster(timeline, 9);
    start_all(&mut c);
    c.run_until(2_999);
    let during = heights(&c);
    assert_eq!(during[3], 0, "the isolated node commits nothing");
    // Pipelined commits need consecutive honest leaders, and the isolated
    // node leads a quarter of the views: slow, but not stopped.
    assert!(
        during[..3].iter().all(|&h| h >= 5),
        "the majority keeps going: {during:?}"
    );
    let target = during[0] + 10;
    assert_eq!(
        reach(&mut c, 60_000, target),
        Stop::Done,
        "{:?}",
        heights(&c)
    );
    assert!(check(&c).is_empty(), "{:?}", check(&c));
}

#[test]
fn client_transactions_are_committed_once_in_one_order() {
    let setup = Setup::new(&[1, 2, 3, 4]);
    let parts = setup.parts();
    let n = parts.net.len();
    let config = ClientConfig {
        stale: 100,
        gapped: 100,
        invalid: 100,
        ..ClientConfig::valid(6)
    };
    let mut c =
        parts
            .cluster(FixedDelay(10), 3)
            .with_source(Clients::new(config, *parts.net.context(), n));
    start_all(&mut c);
    assert_eq!(reach(&mut c, 60_000, 25), Stop::Done);
    assert!(check(&c).is_empty(), "{:?}", check(&c));
    let node = c.node(0);
    assert!(node.applied_txs() > 20, "{}", node.applied_txs());
    // Every committed entry decodes as a transaction; bodies tampered after
    // signing fail verification, as the clients intended.
    let limits = parts.net.genesis().limits();
    let (mut valid, mut invalid) = (0, 0);
    let mut seen = std::collections::BTreeSet::new();
    for block in &node.ledger {
        for entry in block.payload().transactions() {
            assert!(
                seen.insert(entry.clone()),
                "one queue never yields a tx twice"
            );
            let tx = Transaction::decode_entry(entry, limits).unwrap();
            match tx.verify(
                parts.net.context(),
                limits,
                &sagittarius_crypto::Blake3Hasher,
                &sagittarius_crypto::Ed25519Verifier,
            ) {
                Ok(_) => valid += 1,
                Err(_) => invalid += 1,
            }
        }
    }
    assert!(valid > 0 && invalid > 0, "{valid} valid, {invalid} invalid");
}

#[test]
fn client_kinds_follow_the_configured_shares() {
    let setup = Setup::new(&[1]);
    let config = ClientConfig {
        stale: 200,
        gapped: 100,
        invalid: 50,
        ..ClientConfig::valid(3)
    };
    let mut clients = Clients::new(config, *setup.net.context(), 1);
    let mut rng = Rng::seeded(4);
    let mut counts = std::collections::BTreeMap::new();
    let mut nonces = [0u64; 3];
    for i in 0..3000 {
        let client = i % 3;
        let (kind, tx) = clients.make(client, &mut rng);
        *counts.entry(kind).or_insert(0) += 1;
        match kind {
            TxKind::Valid | TxKind::Invalid => assert_eq!(tx.nonce, nonces[client]),
            TxKind::Stale => assert!(tx.nonce < nonces[client]),
            TxKind::Gapped => assert!(tx.nonce > nonces[client]),
        }
        if kind == TxKind::Valid {
            nonces[client] += 1;
        }
        assert_eq!(tx.sender, clients.public_key(client));
    }
    let share = |k| counts.get(&k).copied().unwrap_or(0);
    assert!((450..750).contains(&share(TxKind::Stale)), "{counts:?}");
    assert!((200..400).contains(&share(TxKind::Gapped)), "{counts:?}");
    assert!((80..230).contains(&share(TxKind::Invalid)), "{counts:?}");
}

#[test]
fn a_full_queue_rejects_submissions_and_counts_them_per_client() {
    let mut setup = Setup::new(&[1, 1, 1, 1]);
    setup.tx_queue = 3;
    let parts = setup.parts();
    let config = ClientConfig {
        every: (0, 1),
        until: Some(400),
        ..ClientConfig::valid(4)
    };
    let mut c =
        parts
            .cluster(FixedDelay(10), 2)
            .with_source(Clients::new(config, *parts.net.context(), 4));
    start_all(&mut c);
    assert_eq!(reach(&mut c, 30_000, 15), Stop::Done);
    assert!(check(&c).is_empty(), "{:?}", check(&c));
    let rejected: u64 = c.nodes().map(|n| n.queue.rejected()).sum();
    let per_client: u64 = c.nodes().flat_map(|n| n.rejected.values()).sum();
    assert!(rejected > 100, "{rejected}");
    assert_eq!(rejected, per_client);
    assert!(c.nodes().all(|n| n.queue.len() <= 3));
    assert!(c.node(0).applied_txs() > 0);
}

/// D-57: a journal failure after the write leaves the record durable but
/// unacknowledged; the node stops signing until it restarts, then recovers
/// the record and rejoins without signing anything twice.
#[test]
fn journal_faults_stop_signing_until_restart_and_never_double_sign() {
    for fault in [JournalFault::BeforeWrite, JournalFault::AfterWrite] {
        let setup = Setup::with_timing(&[1, 1, 1, 1], FAST);
        let parts = setup.parts();
        let mut c = parts.cluster(FixedDelay(5), 21);
        start_all(&mut c);
        c.run_until(200);
        c.node_mut(1).inject_journal_fault(fault);
        let signed = c.node(1).signed.len();
        c.run_until(1_000);
        // At most the statement in flight completes; after the failed append
        // the node signs nothing more.
        let stalled = c.node(1).signed.len();
        assert!(stalled <= signed + 1, "{fault:?}: {signed} -> {stalled}");
        assert_eq!(
            reach(&mut c, 30_000, 20),
            Stop::Done,
            "the other three keep going"
        );
        c.crash(1);
        c.start(1);
        let target = heights(&c).into_iter().max().unwrap() + 10;
        assert_eq!(reach(&mut c, 60_000, target), Stop::Done, "{fault:?}");
        assert!(c.node(1).signed.len() > stalled, "{fault:?}: signs again");
        assert!(check(&c).is_empty(), "{fault:?}: {:?}", check(&c));
    }
}

/// D-57: a crash at every millisecond around several commits. Finality
/// writes in flight are lost and re-derived; a crash between the store write
/// and execution is repaired by replaying the store into the ledger.
#[test]
fn crashes_at_every_finality_boundary_keep_store_and_ledger_consistent() {
    let setup = Setup::new(&[1, 1, 1, 1]);
    let parts = setup.parts();
    let (mut replays, mut runs) = (0, 0);
    for at in 300..360 {
        let mut c = parts.cluster(FixedDelay(5), 13);
        start_all(&mut c);
        c.run_until(at);
        let node = c.node(2);
        let (store_tip, _) = sagittarius_types::BlockStore::finalized_tip(&node.store).unwrap();
        let behind = store_tip.get() > node.ledger.len() as u64;
        c.crash(2);
        c.run_until(at + 50);
        c.start(2);
        if behind {
            assert!(c.node(2).replayed > 0, "crash at {at}");
            replays += 1;
        }
        let target = heights(&c).into_iter().max().unwrap() + 5;
        assert_eq!(reach(&mut c, 60_000, target), Stop::Done, "crash at {at}");
        let violations = check(&c);
        assert!(violations.is_empty(), "crash at {at}: {violations:?}");
        runs += 1;
    }
    assert_eq!(runs, 60);
    assert!(
        replays > 0,
        "some crash landed between finality and execution"
    );
}

#[test]
fn an_overflow_after_gst_is_a_violation() {
    let setup = Setup::new(&[1, 1, 1, 1]);
    let parts = setup.parts();
    let mut c = parts.cluster(FixedDelay(50), 1).with_lane_capacity(1);
    start_all(&mut c);
    c.run_until(2_000);
    let v = overflow_violations(&c, 0);
    assert!(
        v.iter().any(|v| matches!(v, Violation::Overflow { .. })),
        "a one-message lane overflows under consensus traffic"
    );
    assert!(overflow_violations(&c, u64::MAX).is_empty());
}

#[test]
fn fault_timelines_replay_exactly() {
    let setup = Setup::new(&[1, 1, 1, 1]);
    let parts = setup.parts();
    let run = |seed| {
        let timeline = Timeline::synchronous(30).then(Phase {
            loss: 200,
            dup: 200,
            delay: Some((1, 200)),
            ..Phase::new(0, Some(1_500))
        });
        let config = ClientConfig::valid(3);
        let mut c = parts.cluster(timeline, seed).with_source(Clients::new(
            config,
            *parts.net.context(),
            4,
        ));
        start_all(&mut c);
        c.run_until(3_000);
        c
    };
    let (a, b, other) = (run(8), run(8), run(9));
    assert_eq!(a.trace().first_divergence(b.trace()), None);
    assert_eq!(a.net_stats(), b.net_stats());
    assert!(a.trace().first_divergence(other.trace()).is_some());
}

#[test]
fn network_fixtures_report_gst_and_reject_a_delta_above_the_genesis_bound() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("regressions");
    let fixture =
        sagittarius_sim::Fixture::load(&dir.join("split-heals-with-clients.fixture")).unwrap();
    let outcome = run_fixture(&fixture).unwrap();
    assert!(outcome.passed(), "{:?}", outcome.violations);
    assert_eq!(outcome.gst, Some(3_000));
    assert!(outcome.end_ms > 3_000);
    assert!(outcome.txs > 0);
    assert!(outcome.net.lost > 0 && outcome.net.duplicated > 0);

    let mut too_slow = fixture.clone();
    too_slow.set("delta", 251);
    assert!(
        run_fixture(&too_slow).is_err(),
        "δ must not exceed Δ = 250 ms"
    );
    let mut unknown = fixture;
    unknown.set("scenario", "nope");
    assert!(run_fixture(&unknown).is_err());
}
