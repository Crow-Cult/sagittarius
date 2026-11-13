//! E6.2: block timestamps (D-138, D-155, D-156) through the reducer and the
//! block rules, on a protocol version 2 network. Clock readings arrive with
//! the inputs that use them: the vote rule reads the clock handed in with the
//! message, the proposer the one handed in with its batch.

mod harness;
mod solo;

use harness::Leaders;
use sagittarius_consensus::{Effect, Input};
use sagittarius_testkit::TestNetwork;
use sagittarius_types::{
    BlockError, ConsensusMsg, MAX_CLOCK_AHEAD, Millis, ParentCertificate, Payload, Round,
    ValidatedBlock,
};
use solo::{Solo, follower, votes};

fn r(view: u64) -> Round {
    Round::new(view)
}

/// Block 1 on genesis at `timestamp`, validated.
fn first_block(net: &TestNetwork, timestamp: u64) -> ValidatedBlock {
    let parent = net.genesis_parent();
    let raw = net.block_at(
        &parent,
        ParentCertificate::Genesis,
        r(1),
        Payload::new(vec![vec![0, 7]]),
        Millis::new(timestamp),
    );
    net.block_validator().validate_block(raw, &parent).unwrap()
}

const NOW: u64 = 1_800_000_000_000;

#[test]
fn a_block_within_the_clock_bound_gets_a_vote() {
    let net = TestNetwork::v2(&[1, 1, 1, 1]);
    let validator = net.block_validator();
    let leaders = Leaders(&net);
    let mut node = Solo::new(&net, &validator, &leaders, follower(&net));
    node.clock = Millis::new(NOW);
    // Exactly MAX_CLOCK_AHEAD ahead is still within the bound.
    let block = first_block(&net, NOW + MAX_CLOCK_AHEAD.get());
    let effects = node.propose(&block);
    assert_eq!(votes(&effects), vec![(r(1), block.id())]);
    assert!(node.state.clock_refusals().is_empty());
    assert_eq!(node.state.clock(), Millis::new(NOW));
}

#[test]
fn a_block_too_far_ahead_is_kept_but_not_voted_for() {
    let net = TestNetwork::v2(&[1, 1, 1, 1]);
    let validator = net.block_validator();
    let leaders = Leaders(&net);
    let mut node = Solo::new(&net, &validator, &leaders, follower(&net));
    node.clock = Millis::new(NOW);
    let block = first_block(&net, NOW + MAX_CLOCK_AHEAD.get() + 1);
    let effects = node.propose(&block);
    assert!(votes(&effects).is_empty(), "{effects:?}");
    assert_eq!(node.state.clock_refusals(), &[r(1)]);
    // The block is stored: a quorum of other clocks may still certify it.
    assert!(node.state.tree().get(&block.id()).is_some());
}

#[test]
fn the_clock_never_goes_back_and_a_late_message_carries_the_newer_reading() {
    let net = TestNetwork::v2(&[1, 1, 1, 1]);
    let validator = net.block_validator();
    let leaders = Leaders(&net);
    let mut node = Solo::new(&net, &validator, &leaders, follower(&net));
    node.clock = Millis::new(NOW + 10_000);
    node.deliver(ConsensusMsg::Transactions(Payload::new(Vec::new())));
    // An earlier reading does not lower the clock (a stepped-back wall clock).
    node.clock = Millis::new(NOW);
    let block = first_block(&net, NOW + 10_000);
    let effects = node.propose(&block);
    assert_eq!(node.state.clock(), Millis::new(NOW + 10_000));
    assert_eq!(votes(&effects), vec![(r(1), block.id())]);
}

/// The proposer stamps its block with the clock handed in with the batch,
/// kept above the parent's timestamp.
#[test]
fn the_proposer_uses_its_clock_and_stays_above_the_parent() {
    for (clock, expected) in [(NOW, NOW), (0, 1)] {
        let net = TestNetwork::v2(&[1, 1, 1, 1]);
        let validator = net.block_validator();
        let leaders = Leaders(&net);
        let leader = net.leader_index(r(1));
        let mut node = Solo::new(&net, &validator, &leaders, leader);
        let request = node
            .history
            .iter()
            .find_map(|e| match e {
                Effect::RequestBatch { request, .. } => Some(*request),
                _ => None,
            })
            .expect("the view 1 leader asks for a batch");
        let payload = Payload::new(Vec::new())
            .validate(net.genesis().limits())
            .unwrap();
        let effects = node.input(Input::BatchReady(request, payload, Millis::new(clock)));
        let proposal = effects
            .iter()
            .find_map(|e| match e {
                Effect::Broadcast(ConsensusMsg::Proposal(p)) => Some(p.clone()),
                _ => None,
            })
            .expect("the leader proposes");
        assert_eq!(proposal.block.header.timestamp, Some(Millis::new(expected)));
    }
}

#[test]
fn block_rules_check_timestamp_presence_and_order() {
    let v2 = TestNetwork::v2(&[1, 1, 1, 1]);
    let genesis = v2.genesis_parent();
    let block = first_block(&v2, 5);
    // Not above the parent.
    let child = v2.block_at(
        &block.as_parent(),
        ParentCertificate::Quorum(v2.full_qc(r(1), block.id())),
        r(2),
        Payload::default(),
        Millis::new(5),
    );
    assert_eq!(
        v2.block_validator()
            .validate_block(child, &block.as_parent())
            .unwrap_err(),
        BlockError::TimestampNotAboveParent {
            timestamp: Millis::new(5),
            parent: Millis::new(5),
        }
    );
    // Missing in version 2.
    let mut missing = block.to_block();
    missing.header.timestamp = None;
    assert_eq!(
        v2.block_validator()
            .validate_block(missing, &genesis)
            .unwrap_err(),
        BlockError::TimestampPresence {
            protocol_version: 2
        }
    );
    // Present before version 2.
    let v0 = TestNetwork::new(&[1, 1, 1, 1]);
    let mut extra = v0.block(
        &v0.genesis_parent(),
        ParentCertificate::Genesis,
        r(1),
        Payload::default(),
    );
    assert_eq!(extra.header.timestamp, None);
    extra.header.timestamp = Some(Millis::new(1));
    assert_eq!(
        v0.block_validator()
            .validate_block(extra, &v0.genesis_parent())
            .unwrap_err(),
        BlockError::TimestampPresence {
            protocol_version: 0
        }
    );
}
