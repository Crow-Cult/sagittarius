//! D-60, D-65 to D-68: a node hundreds of blocks behind catches up through
//! verified committed ranges served from block stores, also when peers
//! withhold sync answers or the network loses requests.

use sagittarius_sim::scenarios::{ConsensusNode, Roles, Setup, check, honest_reach};
use sagittarius_sim::{Cluster, FixedDelay, Network, Stop, Timeline};
use sagittarius_types::{ConsensusMsg, Timing};

const FAST: Timing = Timing {
    delta_ms: 20,
    base_ms: 100,
    cap_ms: 2_000,
};

type Sim<'a, Net> = Cluster<ConsensusNode<'a>, Net>;

fn heights<Net: Network<ConsensusMsg>>(c: &Sim<'_, Net>) -> Vec<usize> {
    c.nodes().map(|n| n.ledger.len()).collect()
}

/// The node with the least stake (so it rarely leads) is down long enough
/// for the others to finalize far more than one sync window; then it
/// restarts. Returns its index and the heights behind and ahead.
fn lagging_run<Net: Network<ConsensusMsg>>(
    c: &mut Sim<'_, Net>,
    down_until: u64,
) -> (usize, usize, usize) {
    let lag = (0..c.len()).min_by_key(|&i| c.node(i).power()).unwrap();
    for i in 0..c.len() {
        c.start(i);
    }
    c.run_until(200);
    c.crash(lag);
    c.run_until(down_until);
    let behind = c.node(lag).ledger.len();
    let ahead = (0..c.len())
        .filter(|&i| i != lag)
        .map(|i| c.node(i).ledger.len())
        .max()
        .unwrap();
    c.start(lag);
    (lag, behind, ahead)
}

#[test]
fn a_node_hundreds_of_blocks_behind_catches_up_through_ranges() {
    let setup = Setup::with_timing(&[1, 10, 10, 10], FAST);
    let parts = setup.parts();
    let mut c = parts.cluster(FixedDelay(5), 4);
    let (lag, behind, ahead) = lagging_run(&mut c, 8_000);
    let window = parts.net.genesis().limits().max_sync_blocks as usize;
    assert!(ahead - behind > 2 * window, "{behind} vs {ahead}");
    let target = ahead + 10;
    assert_eq!(
        c.run_while(60_000, |c| honest_reach(c, target)),
        Stop::Done,
        "{:?}",
        heights(&c)
    );
    assert!(check(&c).is_empty(), "{:?}", check(&c));
    let lagging = c.node(lag);
    let ranges = lagging.range_fetches;
    assert!(
        usize::try_from(ranges).unwrap() >= (ahead - behind) / window,
        "{ranges} ranges"
    );
    let served: u64 = c.nodes().map(|n| n.ranges_served).sum();
    assert!(served >= ranges, "every range was answered from a store");
    // The executor replayed every block: equal roots are part of `check`.
    assert_eq!(lagging.roots.len(), lagging.ledger.len());
}

#[test]
fn ranges_survive_peers_that_withhold_sync_and_a_lossy_network() {
    // A validator with power 10 of 41 answers no sync request at all; the
    // network loses a fifth of all messages while node 0 catches up.
    let setup = Setup::with_timing(&[1, 10, 10, 10, 10], FAST);
    let byzantine = (0..5).find(|&i| setup.net.power(i) == 10).unwrap();
    let parts = setup.parts_with(Roles::honest(5).byzantine(byzantine));
    let timeline = Timeline::synchronous(15).then("8000..12000 loss=200".parse().unwrap());
    let mut c = parts.cluster(timeline, 6);
    c.node_mut(byzantine)
        .set_program("withhold=sync".parse().unwrap());
    let (lag, behind, ahead) = lagging_run(&mut c, 8_000);
    assert_ne!(lag, byzantine);
    assert!(ahead - behind > 128, "{behind} vs {ahead}");
    let target = ahead + 10;
    assert_eq!(
        c.run_while(120_000, |c| honest_reach(c, target)),
        Stop::Done,
        "{:?}",
        heights(&c)
    );
    assert!(check(&c).is_empty(), "{:?}", check(&c));
    let withheld = c.node(byzantine).program.as_ref().unwrap().stats.dropped;
    assert!(withheld > 0, "the Byzantine node refused to answer");
    assert!(c.node(lag).range_fetches > 0);
}
