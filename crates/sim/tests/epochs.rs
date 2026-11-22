//! E6.4 with the real reducer: a version 2 cluster closes epoch 0 at its
//! boundary and starts epoch 1 on the closing block (D-151, D-165, D-166);
//! no suffix block reaches a ledger, and a node restarted inside epoch 1
//! recovers there (D-167).

use sagittarius_sim::scenarios::{Setup, check};
use sagittarius_sim::{Cluster, FixedDelay, Stop};
use sagittarius_types::{EpochNumber, ParentCertificate};

const POWERS: [u64; 4] = [1, 2, 3, 4];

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
