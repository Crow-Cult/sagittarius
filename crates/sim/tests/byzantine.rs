//! E3.3: Byzantine validators (D-49). Twins equivocate; behavior programs
//! withhold, delay, split, replay, corrupt, and forge. Honest nodes must stay
//! safe (no fork, no root mismatch, no honest double-sign, no forged
//! attribution, no halt) and keep committing with one Byzantine validator
//! of four.

use sagittarius_sim::scenarios::{
    ClientConfig, Clients, ConsensusNode, Program, Roles, Setup, Stats, Violation, check,
    equivocations, honest_reach,
};
use sagittarius_sim::{Cluster, FixedDelay, Network, Stop, Timeline};
use sagittarius_types::{ConsensusMsg, Timing};

const FAST: Timing = Timing {
    delta_ms: 20,
    base_ms: 100,
    cap_ms: 2_000,
};

type Sim<'a, Net> = Cluster<ConsensusNode<'a>, Net>;

fn start_all<Net: Network<ConsensusMsg>>(c: &mut Sim<'_, Net>) {
    for i in 0..c.len() {
        c.start(i);
    }
}

fn honest_heights<Net: Network<ConsensusMsg>>(c: &Sim<'_, Net>) -> Vec<usize> {
    c.nodes()
        .filter(|n| !n.byzantine)
        .map(|n| n.ledger.len())
        .collect()
}

/// Validator 3 of four runs `program`; returns its stats after every honest
/// node applied `height` blocks.
fn byzantine_run(program: &str, seed: u64, height: usize) -> Stats {
    let setup = Setup::with_timing(&[1, 1, 1, 1], FAST);
    let parts = setup.parts_with(Roles::honest(4).byzantine(3));
    let mut c = parts.cluster(FixedDelay(5), seed);
    c.node_mut(3).set_program(program.parse().unwrap());
    start_all(&mut c);
    let stop = c.run_while(120_000, |c| honest_reach(c, height));
    assert_eq!(stop, Stop::Done, "{program}: {:?}", honest_heights(&c));
    let violations = check(&c);
    assert!(violations.is_empty(), "{program}: {violations:?}");
    c.node(3).program.as_ref().unwrap().stats
}

#[test]
fn twins_equivocate_and_honest_nodes_stay_safe_and_live() {
    let setup = Setup::with_timing(&[1, 1, 1, 1], FAST);
    // Validator 0 runs on nodes 0 and 4, each with its own transaction
    // queue, so when validator 0 leads, the twins propose different blocks
    // and each votes for its own. Then partitions move the twins between
    // the honest nodes, so each twin builds on what its side saw.
    let parts = setup.parts_with(Roles::honest(4).twin(0));
    let mut caught = 0;
    let mut detected = 0;
    for seed in 1..=4 {
        let timeline = Timeline::synchronous(15)
            .then("1000..1700 partition=0,1,2|4,3".parse().unwrap())
            .then("1700..2400 partition=4,1,2|0,3".parse().unwrap())
            .then("2400..3100 partition=0,2,3|4,1".parse().unwrap())
            .then("3100..3800 partition=4,2,3|0,1".parse().unwrap());
        let gst = timeline.gst().unwrap();
        let mut c = parts
            .cluster(timeline, seed)
            .with_source(Clients::new(ClientConfig::valid(8), *parts.net.context()));
        start_all(&mut c);
        c.run_until(gst);
        let target = honest_heights(&c).into_iter().max().unwrap() + 10;
        let stop = c.run_while(gst + 60_000, |c| honest_reach(c, target));
        assert_eq!(stop, Stop::Done, "seed {seed}: {:?}", honest_heights(&c));
        let violations = check(&c);
        assert!(violations.is_empty(), "seed {seed}: {violations:?}");
        let evidence = equivocations(&c);
        assert!(
            evidence
                .iter()
                .all(|v| matches!(v, Violation::DoubleSign { validator: 0, .. })),
            "{evidence:?}"
        );
        caught += evidence.len();
        // E9.5 (D-221): honest nodes caught some of it.
        detected += sagittarius_sim::scenarios::caught(&c);
    }
    assert!(caught > 0, "the twins signed conflicting statements");
    assert!(detected > 0, "honest nodes caught the twins");
}

#[test]
fn a_silent_validator_cannot_stop_progress() {
    let stats = byzantine_run("silent", 1, 20);
    assert!(stats.dropped > 0);
}

#[test]
fn withheld_votes_and_split_proposals_cost_time_not_safety() {
    let stats = byzantine_run("withhold=votes split=0", 2, 20);
    assert!(stats.dropped > 0);
    byzantine_run("withhold=newviews,timeouts,sync", 3, 20);
}

/// The leader-wait attack: a Byzantine node reveals its newest QC late, so
/// a leader that did not wait would propose on an older one and honest
/// locked nodes would refuse to vote. The HotStuff-2 wait absorbs it.
#[test]
fn a_late_qc_reveal_is_absorbed() {
    let stats = byzantine_run("delay=newviews,proposals:300", 4, 20);
    assert!(stats.delayed > 0);
    byzantine_run("delay=votes,timeouts:150", 5, 20);
}

#[test]
fn replayed_messages_change_nothing() {
    let stats = byzantine_run("replay=500", 6, 30);
    assert!(stats.replayed > 10, "{stats:?}");
}

#[test]
fn corrupted_messages_are_rejected() {
    let stats = byzantine_run("corrupt=500", 7, 20);
    assert!(stats.corrupted > 0 && stats.undecodable > 0, "{stats:?}");
}

/// A Byzantine node relabels its votes with honest validators' IDs. It
/// cannot sign for them, so verification must reject every forgery; the
/// attribution check would flag any certificate that counted one.
#[test]
fn forged_votes_never_count() {
    let stats = byzantine_run("impersonate", 8, 20);
    assert!(stats.forged > 5, "{stats:?}");
}

#[test]
fn everything_at_once_with_clients_and_a_lossy_start() {
    let setup = Setup::with_timing(&[1, 2, 3, 4], FAST);
    // Validator 0 (power 1 of 10) is Byzantine and also twinned.
    let parts = setup.parts_with(Roles::honest(4).twin(0));
    let timeline = Timeline::synchronous(15)
        .then("0..1500 loss=200 dup=200 delay=1..80".parse().unwrap())
        .then("1500..2500 partition=0,1|4,2,3".parse().unwrap());
    let gst = timeline.gst().unwrap();
    let mut c = parts.cluster(timeline, 9).with_source(Clients::new(
        ClientConfig::valid(6).mixed(50),
        *parts.net.context(),
    ));
    let program: Program =
        "withhold=timeouts delay=newviews:100 replay=200 corrupt=100 impersonate"
            .parse()
            .unwrap();
    c.node_mut(0).set_program(program.clone());
    c.node_mut(4).set_program(program);
    start_all(&mut c);
    c.run_until(gst);
    let target = honest_heights(&c).into_iter().max().unwrap() + 15;
    let stop = c.run_while(gst + 60_000, |c| honest_reach(c, target));
    assert_eq!(stop, Stop::Done, "{:?}", honest_heights(&c));
    assert!(check(&c).is_empty(), "{:?}", check(&c));
    let honest = c.node(1);
    assert!(honest.receipts.get("applied").copied().unwrap_or(0) > 0);
}

#[test]
#[should_panic(expected = "only Byzantine validators deviate")]
fn an_honest_node_cannot_be_given_a_program() {
    let setup = Setup::new(&[1, 1, 1, 1]);
    let parts = setup.parts();
    let mut c = parts.cluster(FixedDelay(5), 1);
    c.node_mut(0).set_program("silent".parse().unwrap());
}

#[test]
fn byzantine_fixtures_declare_twins_and_programs() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("regressions");
    let fixture = sagittarius_sim::Fixture::load(&dir.join("twins-and-forgery.fixture")).unwrap();
    let outcome = sagittarius_sim::scenarios::run_fixture(&fixture).unwrap();
    assert!(outcome.passed(), "{:?}", outcome.violations);
    assert_eq!(outcome.heights.len(), 5, "four validators, one twin");
    assert!(outcome.equivocations > 0, "the twins equivocated");

    for (key, value) in [
        ("twins", "7"),
        ("byzantine.9", "silent"),
        ("byzantine.1", "shout"),
        ("timing", "20,10,2000"),
    ] {
        let mut bad = fixture.clone();
        bad.set(key, value);
        assert!(
            sagittarius_sim::scenarios::run_fixture(&bad).is_err(),
            "{key} = {value}"
        );
    }
}
