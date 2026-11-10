//! H1 across a real restart (verification review, 2026-11-10): a node whose
//! journal holds a halt restarts halted, reports it, and votes in no later
//! view, while the other three keep finalizing.

mod common;

use common::{Cluster, WAIT, reach};
use sagittarius_safety::{HaltEvidence, SafetyConfig, SafetyRecord, SafetyRules};
use sagittarius_storage::DataDir;
use sagittarius_types::{BlockId, Digest, Round, SafetyJournal};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_restarted_with_a_halt_in_its_journal_stays_halted() {
    let cluster = Cluster::new(4, "halt");
    let mut nodes = Vec::new();
    for i in 0..4 {
        nodes.push(cluster.start(i).await);
    }
    reach(&mut nodes[0], 5).await;
    nodes.pop().unwrap().stop().await.unwrap();

    // Write a halt into the stopped node's journal, as H1 would have.
    let genesis = cluster.net.genesis();
    let dir = DataDir::open(&cluster.spec(3).data_dir, genesis.context()).unwrap();
    let mut journal = dir.journal(SafetyRecord::from_bytes, u64::MAX).unwrap();
    let certs = cluster.net.cert_verifier();
    let config = SafetyConfig::new(
        *genesis.context(),
        genesis.validator_set(),
        cluster.net.id(3),
    )
    .unwrap();
    let mut rules = SafetyRules::recover(config, &certs, &journal.recover().unwrap())
        .unwrap()
        .rules;
    let qc = |byte: u8| {
        certs
            .verify_qc(
                &cluster
                    .net
                    .full_qc(Round::new(1_000_000), BlockId::new(Digest::new([byte; 32]))),
            )
            .unwrap()
    };
    let evidence = HaltEvidence::conflicting_qcs(&qc(1), &qc(2)).unwrap();
    let halt = rules.halt(evidence).unwrap();
    journal.append(halt.record().clone()).unwrap();
    // The data directory is locked while open.
    drop(journal);
    drop(dir);

    let mut back = cluster.start(3).await;
    let status = back
        .wait_for(WAIT, |s| s.started && s.halted)
        .await
        .unwrap_or_else(|s| panic!("not reported halted: {s:?}"));
    let voted = status.last_voted;
    let tip = nodes[0].status().committed.get();
    reach(&mut nodes[0], tip + 10).await;
    let status = back.status();
    assert!(status.halted, "{status:?}");
    assert_eq!(
        status.last_voted, voted,
        "a halted node votes in no later view"
    );
    nodes.push(back);
    for node in nodes {
        node.stop().await.unwrap();
    }
}
