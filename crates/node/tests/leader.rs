//! D-190: `/status` names the on-track proposer of the next view, so an
//! operator (and the benchmark) can tell which validator a view waits on.
//! Here with one validator down, so the name depends on the parent block.

mod common;

use std::collections::BTreeMap;
use std::time::Duration;

use common::{Cluster, reach};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_status_names_the_next_views_on_track_proposer() {
    let cluster = Cluster::new(4, "next-leader");
    let mut nodes = Vec::new();
    for i in 0..4 {
        nodes.push(cluster.start(i).await);
    }
    for node in &mut nodes {
        reach(node, 5).await;
    }
    // With validator 3 down, its views go to another active validator,
    // chosen with the parent's proposer left out (D-104): the parent the
    // status uses matters.
    nodes.pop().unwrap().kill().await;
    let past = nodes[0].status().committed.get() + 20;
    for node in &mut nodes {
        reach(node, past).await;
    }
    // What node 0 said, by view: the next view's on-track proposer.
    let mut said = BTreeMap::new();
    for _ in 0..5_000 {
        let s = nodes[0].status();
        if let Some(leader) = s.next_leader {
            assert!(
                (0..3).any(|i| cluster.net.id(i) == leader),
                "a validator that is up: {s:?}"
            );
            said.insert(s.view.get(), leader);
        }
        if said.len() >= 40 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    assert!(said.len() >= 40, "the status named a leader in many views");
    let target = nodes[0].status().committed.get() + 5;
    for node in &mut nodes {
        reach(node, target).await;
    }
    for node in nodes {
        node.stop().await.unwrap();
    }
    // Every finalized block entered on track (its parent certified the view
    // before) was proposed by the validator the status named in that view.
    let mut checked = 0;
    for (round, justified, proposer) in cluster.rounds(0) {
        if justified + 1 != round {
            continue;
        }
        if let Some(named) = said.get(&justified) {
            assert_eq!(*named, proposer, "view {round}");
            checked += 1;
        }
    }
    assert!(checked >= 20, "{checked} views compared");
}
