//! E6.4 with the real reducer: a version 2 cluster closes epoch 0 at its
//! boundary and starts epoch 1 on the closing block (D-151, D-165, D-166);
//! no suffix block reaches a ledger, and a node restarted inside epoch 1
//! recovers there (D-167).

use sagittarius_sim::scenarios::{Setup, check};
use sagittarius_sim::{Cluster, FixedDelay, Stop};
use sagittarius_types::{EpochNumber, ParentCertificate};

const POWERS: [u64; 4] = [1, 2, 3, 4];

/// E6.5: a key outside the set follows by committed ranges across a
/// boundary that leaves it out, signs nothing, and is sent none of the
/// set's broadcasts (D-153, D-170, D-172).
#[test]
fn a_key_outside_the_set_follows_across_the_boundary() {
    let setup = Setup::new(&POWERS).at_version(&POWERS, 2).with_extra(1);
    let parts = setup.parts();
    let mut cluster = parts.cluster(FixedDelay(5), 12);
    assert_eq!(cluster.len(), 5);
    for i in 0..cluster.len() {
        cluster.start(i);
    }
    let stop = cluster.run_while(60_000, |c: &Cluster<_, _>| {
        c.nodes().all(|n| n.ledger.len() >= 1_020)
    });
    assert_eq!(stop, Stop::Done);
    assert!(check(&cluster).is_empty(), "{:?}", check(&cluster));
    let follower = cluster.node(4);
    assert!(follower.following);
    assert!(follower.signed.is_empty());
    assert!(follower.range_fetches > 0);
    assert_eq!(follower.heard_following, 0);
    assert_eq!(follower.epoch_members(), vec![vec![0, 1, 2, 3]; 2]);
    assert_eq!(follower.roots[999], cluster.node(0).roots[999]);
}

#[test]
fn each_epoch_starts_on_the_closing_block_and_suffix_blocks_stay_out() {
    let setup = Setup::new(&POWERS).at_version(&POWERS, 2);
    let parts = setup.parts();
    let mut cluster = parts.cluster(FixedDelay(5), 11);
    for i in 0..cluster.len() {
        cluster.start(i);
    }
    let stop = cluster.run_while(60_000, |c: &Cluster<_, _>| {
        c.nodes().all(|n| n.ledger.len() >= 1_010)
    });
    assert_eq!(stop, Stop::Done);
    cluster.crash(2);
    cluster.run_until(cluster.now() + 300);
    cluster.start(2);
    let stop = cluster.run_while(60_000, |c: &Cluster<_, _>| {
        c.nodes().all(|n| n.ledger.len() >= 1_060)
    });
    assert_eq!(stop, Stop::Done);
    assert!(check(&cluster).is_empty(), "{:?}", check(&cluster));
    for node in cluster.nodes() {
        let ledger = &node.ledger;
        for (i, block) in ledger.iter().enumerate() {
            let expected = EpochNumber::new(u64::try_from(i).unwrap() / 1_000);
            assert_eq!(block.header().epoch, expected, "height {}", i + 1);
        }
        let first = &ledger[1_000];
        assert_eq!(
            first.header().justify,
            ParentCertificate::EpochStart(EpochNumber::new(1))
        );
        assert_eq!(first.header().parent_id, ledger[999].id());
        // Epoch 1's rounds start again above its root's view 0.
        assert!(first.round().get() < 50, "{}", first.round());
        let mut powers = node.epoch_powers();
        for set in &mut powers {
            set.sort_unstable();
        }
        assert_eq!(powers, vec![POWERS.to_vec(); 2]);
    }
}

/// D-178: the validator that commits the closing block sends the QC that
/// committed it, so on a healthy network the others close at once: nobody
/// signs a timeout or range-syncs to the boundary (D-169).
#[test]
fn the_closing_qc_reaches_every_validator_without_a_timeout_or_a_sync() {
    use sagittarius_safety::Authorization;
    let setup = Setup::new(&POWERS).at_version(&POWERS, 2);
    let parts = setup.parts();
    let mut cluster = parts.cluster(FixedDelay(5), 13);
    for i in 0..cluster.len() {
        cluster.start(i);
    }
    let stop = cluster.run_while(60_000, |c: &Cluster<_, _>| {
        c.nodes().all(|n| n.ledger.len() >= 1_010)
    });
    assert_eq!(stop, Stop::Done);
    for node in cluster.nodes() {
        let timeouts: Vec<_> = node
            .signed
            .iter()
            .filter_map(|a| match a {
                Authorization::Timeout(t) => Some((t.epoch, t.view)),
                _ => None,
            })
            .collect();
        assert!(timeouts.is_empty(), "node {}: {timeouts:?}", node.index);
        // Nobody needed the next epoch's messages to learn of the close.
        assert_eq!(node.range_fetches, 0, "node {}", node.index);
    }
}
