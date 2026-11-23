//! E2.4: the reducer driven end to end, in a deterministic cluster and as a
//! single node with a synchronous runtime.

mod harness;
mod solo;

use harness::{Cluster, Leaders, NetConfig, Stage};
use sagittarius_consensus::{Effect, Input, VOTE_WINDOW, WINDOW};
use sagittarius_safety::Authorization;
use sagittarius_testkit::TestNetwork;
use sagittarius_types::{
    BlockId, CertificateProof, ConsensusMsg, Digest, Height, NewView, ParentCertificate, RequestId,
    Round, SyncKind, SyncRequest, SyncResponse, ValidatedBlock,
};
use solo::{Solo, follower, votes};

fn net_config(delay_ms: u64) -> NetConfig {
    NetConfig {
        delay_ms,
        ..NetConfig::default()
    }
}

fn heights(cluster: &Cluster<'_>) -> Vec<usize> {
    cluster.nodes.iter().map(|n| n.ledger.len()).collect()
}

// ----- cluster runs -------------------------------------------------------

#[test]
fn a_healthy_network_commits_one_chain_without_view_changes() {
    for powers in [vec![1u64, 1, 1, 1], vec![1, 2, 3, 4]] {
        let net = TestNetwork::new(&powers);
        let validator = net.block_validator();
        let leaders = Leaders(&net);
        let mut cluster = Cluster::new(&net, &validator, &leaders, net_config(10));
        assert!(
            cluster.run_to_height(10, 2_000),
            "{powers:?}: {:?}",
            heights(&cluster)
        );
        cluster.assert_prefix_compatible();
        cluster.assert_no_double_signing();
        assert_eq!(
            cluster.timeouts_signed(),
            0,
            "{powers:?}: no view should fail"
        );
        // Pipelined two-chain commit: one block per view, committed two views later.
        for node in &cluster.nodes {
            let state = node.state.as_ref().unwrap();
            let lag = state.current_view().get() - node.ledger.last().unwrap().round().get();
            assert!(lag <= 3, "{powers:?}: commit lag {lag}");
            assert!(
                node.ledger
                    .windows(2)
                    .all(|w| w[1].round().get() == w[0].round().get() + 1)
            );
            assert!(!node.halted);
        }
    }
}

#[test]
fn a_silent_validator_costs_view_changes_but_not_progress() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let validator = net.block_validator();
    let leaders = Leaders(&net);
    let mut cluster = Cluster::new(&net, &validator, &leaders, net_config(10));
    cluster.nodes[2].silent = true;
    assert!(cluster.run_to_height(8, 120_000), "{:?}", heights(&cluster));
    assert!(cluster.timeouts_signed() > 0, "its views must time out");
    cluster.assert_prefix_compatible();
    cluster.assert_no_double_signing();
}

/// D-102 to D-104: a silent validator stops signing QCs, so once the
/// activity window has passed it is no longer active and its D-13 views are
/// led on track by a replacement. Only views it led before that time out.
#[test]
fn a_silent_validator_is_replaced_once_the_window_passes() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let validator = net.block_validator();
    let leaders = Leaders(&net);
    let mut cluster = Cluster::new(&net, &validator, &leaders, net_config(10));
    let silent = 2;
    cluster.nodes[silent].silent = true;
    assert!(
        cluster.run_to_height(120, 600_000),
        "{:?}",
        heights(&cluster)
    );
    let timed_out: std::collections::BTreeSet<u64> = cluster
        .nodes
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != silent)
        .flat_map(|(_, n)| &n.signed)
        .filter_map(|a| match a {
            Authorization::Timeout(t) => Some(t.view.get()),
            _ => None,
        })
        .collect();
    let led = |v: u64| net.leader_index(Round::new(v)) == silent;
    assert!(!timed_out.is_empty(), "its first views fail");
    assert!(
        timed_out.iter().all(|&v| led(v) && v <= WINDOW + 3),
        "only its own views, and only before the window passed: {timed_out:?}"
    );
    // The schedule gave it views later on, and they were led by others.
    let ledger = &cluster.nodes[0].ledger;
    let silent_id = net.id(silent);
    let replaced = ledger
        .iter()
        .filter(|b| led(b.round().get()) && b.round().get() > WINDOW + 3)
        .count();
    assert!(replaced > 10, "{replaced} of its D-13 views were replaced");
    assert!(ledger.iter().all(|b| b.header().proposer != silent_id));
    // One block per view after the window: nothing else timed out.
    let tip = ledger.last().unwrap();
    assert!(tip.round().get() - tip.height().get() <= timed_out.len() as u64);
    cluster.assert_prefix_compatible();
    cluster.assert_no_double_signing();
}

/// D-102: a validator that goes down mid-run is still active for a while.
/// Its on-track views time out once each; a view entered by the resulting
/// timeout certificate whose D-13 leader is the same validator is proposed
/// by the backup, so no two views in a row time out.
#[test]
fn a_backup_proposes_when_the_d13_leader_of_a_tc_view_is_down() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let validator = net.block_validator();
    let leaders = Leaders(&net);
    let mut cluster = Cluster::new(&net, &validator, &leaders, net_config(1));
    assert!(cluster.run_to_height(60, 600_000));
    let down = 3;
    cluster.nodes[down].silent = true;
    let limit = cluster.now + 120_000;
    assert!(cluster.run_to_height(160, limit), "{:?}", heights(&cluster));
    let timed_out: std::collections::BTreeSet<u64> = cluster.nodes[0]
        .signed
        .iter()
        .filter_map(|a| match a {
            Authorization::Timeout(t) => Some(t.view.get()),
            _ => None,
        })
        .collect();
    assert!(!timed_out.is_empty());
    assert!(
        timed_out.iter().all(|v| !timed_out.contains(&(v + 1))),
        "consecutive timeouts: {timed_out:?}"
    );
    let rule = sagittarius_consensus::Reputation {
        schedule: &leaders,
        set: net.set(),
    };
    let by_backup = cluster.nodes[0]
        .ledger
        .iter()
        .filter(|b| {
            let r = b.round();
            b.header().proposer != net.id(net.leader_index(r))
                && b.header().proposer == sagittarius_consensus::ProposerRule::backup(&rule, r)
                && net.leader_index(r) == down
        })
        .count();
    assert!(by_backup > 0, "a backup proposed for the down validator");
    cluster.assert_prefix_compatible();
    cluster.assert_no_double_signing();
}

#[test]
fn identical_inputs_give_identical_effects() {
    let run = || {
        let net = TestNetwork::new(&[1, 2, 3, 4]);
        let validator = net.block_validator();
        let leaders = Leaders(&net);
        let config = NetConfig {
            delay_ms: 7,
            duplicate: true,
            jitter: Some((0x5eed, 9)),
        };
        let mut cluster = Cluster::new(&net, &validator, &leaders, config);
        // Mute the lightest validator: the other 9 of 10 power keep quorum.
        let lightest = (0..net.len()).find(|&i| net.power(i) == 1).unwrap();
        cluster.nodes[lightest].silent = true;
        cluster.run_until(4_000);
        cluster
            .nodes
            .iter()
            .map(|n| (n.log.clone(), n.signed.clone()))
            .collect::<Vec<_>>()
    };
    let first = run();
    assert!(first.iter().any(|(log, _)| log.len() > 100));
    assert_eq!(first, run());
}

#[test]
fn duplicated_and_reordered_delivery_never_double_votes_or_double_applies() {
    for seed in [1u64, 2, 3] {
        let net = TestNetwork::new(&[1, 1, 1, 1]);
        let validator = net.block_validator();
        let leaders = Leaders(&net);
        let config = NetConfig {
            delay_ms: 5,
            duplicate: true,
            jitter: Some((seed, 25)),
        };
        let mut cluster = Cluster::new(&net, &validator, &leaders, config);
        // The harness asserts every applied block extends the ledger by one.
        assert!(
            cluster.run_to_height(8, 60_000),
            "seed {seed}: {:?}",
            heights(&cluster)
        );
        cluster.assert_prefix_compatible();
        cluster.assert_no_double_signing();
    }
}

/// A node crashes at each step of one vote's signing path (before the journal
/// write, written but unacknowledged, acknowledged but unsigned, signed but
/// undelivered, released but unsent), then restarts from its journal and
/// ledger. Every stage must actually be hit, and none may lead to two
/// conflicting signatures or a fork.
#[test]
fn a_crash_at_every_signing_boundary_stays_safe_and_recovers() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let validator = net.block_validator();
    let leaders = Leaders(&net);
    // A dry run finds when node 1 authorizes a vote after warm-up.
    let mut dry = Cluster::new(&net, &validator, &leaders, net_config(5));
    dry.run_until(400);
    let authorized_at = dry.nodes[1]
        .log
        .iter()
        .find_map(|(t, e)| match e {
            Effect::PersistSafety { record, .. }
                if *t >= 100 && matches!(record.authorization, Authorization::Vote(_)) =>
            {
                Some(*t)
            }
            _ => None,
        })
        .expect("node 1 votes");

    let mut stages_hit = std::collections::BTreeSet::new();
    for crash_at in authorized_at..authorized_at + 6 {
        let mut cluster = Cluster::new(&net, &validator, &leaders, net_config(5));
        cluster.run_until(crash_at);
        let stages = cluster.stages(1);
        stages_hit.extend(stages.iter().copied());
        cluster.crash(1);
        cluster.run_until(crash_at + 40);
        cluster.restart(1);
        assert!(
            cluster.run_to_height(12, 60_000),
            "crash at {crash_at} during {stages:?}: {:?}",
            heights(&cluster)
        );
        cluster.assert_prefix_compatible();
        cluster.assert_no_double_signing();
    }
    let all: std::collections::BTreeSet<_> = [
        Stage::BeforePersist,
        Stage::PersistedNotAcknowledged,
        Stage::AcknowledgedNotSigned,
        Stage::SignedNotDelivered,
        Stage::ReleasedNotSent,
    ]
    .into_iter()
    .collect();
    assert_eq!(stages_hit, all, "the sweep must cross every boundary");
}

// ----- single node --------------------------------------------------------

#[test]
fn missing_ancestry_blocks_the_vote_until_fetched() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let validator = net.block_validator();
    let leaders = Leaders(&net);
    let chain = net.chain(3);
    let mut solo = Solo::new(&net, &validator, &leaders, follower(&net));

    let effects = solo.propose(&chain[2]);
    assert!(votes(&effects).is_empty(), "no vote without ancestry");
    let fetch = effects
        .iter()
        .find_map(|e| match e {
            Effect::FetchAncestors {
                fetch, block_id, ..
            } => Some((*fetch, *block_id)),
            _ => None,
        })
        .expect("the missing parent is fetched");
    assert_eq!(fetch.1, chain[1].id());
    assert_eq!(
        solo.state.current_view(),
        Round::new(3),
        "entered view 3 by QC_2"
    );

    let response = SyncResponse {
        request_id: RequestId::new(fetch.0.get()),
        blocks: vec![chain[1].to_block(), chain[0].to_block()],
        tip_qc: None,
        certificates: Vec::new(),
    };
    let effects = solo.deliver(ConsensusMsg::SyncResponse(response));
    assert_eq!(votes(&effects), vec![(Round::new(3), chain[2].id())]);
    // Block 2 is now stored and certified (by block 3's justify): C1 commits block 1.
    let finalized: Vec<_> = effects
        .iter()
        .filter_map(|e| match e {
            Effect::PersistFinality { record, .. } => Some(
                record
                    .blocks
                    .iter()
                    .map(ValidatedBlock::id)
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        })
        .collect();
    assert_eq!(finalized, vec![vec![chain[0].id()]]);
}

#[test]
fn duplicate_inputs_neither_vote_nor_apply_twice() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let validator = net.block_validator();
    let leaders = Leaders(&net);
    let chain = net.chain(3);
    let mut solo = Solo::new(&net, &validator, &leaders, follower(&net));
    assert_eq!(votes(&solo.propose(&chain[0])).len(), 1);
    assert!(
        votes(&solo.propose(&chain[0])).is_empty(),
        "duplicate proposal"
    );
    assert_eq!(votes(&solo.propose(&chain[1])).len(), 1);
    let effects = solo.propose(&chain[2]);
    let commit = effects
        .iter()
        .find_map(|e| match e {
            Effect::PersistFinality { commit, .. } => Some(*commit),
            _ => None,
        })
        .expect("block 1 commits");
    let applied = |effects: &[Effect]| {
        effects
            .iter()
            .filter(|e| matches!(e, Effect::ApplyCommitted { .. }))
            .count()
    };
    assert_eq!(applied(&solo.input(Input::FinalityPersisted(commit))), 1);
    assert_eq!(applied(&solo.input(Input::FinalityPersisted(commit))), 0);
    assert_eq!(solo.state.committed().id, chain[0].id());
    // The certificate arriving again does not commit again.
    let effects = solo.propose(&chain[2]);
    assert!(
        !effects
            .iter()
            .any(|e| matches!(e, Effect::PersistFinality { .. }))
    );
}

#[test]
fn conflicting_certificates_halt_the_node_but_sync_is_still_answered() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let validator = net.block_validator();
    let leaders = Leaders(&net);
    let chain = net.chain(2);
    let mut solo = Solo::new(&net, &validator, &leaders, follower(&net));
    solo.propose(&chain[0]);
    let qc = |byte: u8| Some(net.full_qc(Round::new(5), BlockId::new(Digest::new([byte; 32]))));
    let response = |tip_qc| {
        ConsensusMsg::SyncResponse(SyncResponse {
            request_id: RequestId::new(900),
            blocks: Vec::new(),
            tip_qc,
            certificates: Vec::new(),
        })
    };
    let effects = solo.deliver(response(qc(1)));
    assert!(!effects.iter().any(|e| matches!(e, Effect::Halted(_))));
    let effects = solo.deliver(response(qc(2)));
    assert!(effects.iter().any(|e| matches!(e, Effect::Halted(_))));
    assert!(effects.iter().any(|e| matches!(
        e,
        Effect::PersistSafety { record, .. } if record.halt.is_some()
    )));
    assert!(solo.state.halt().is_some());
    assert!(
        solo.state.safety().durable().halt().is_some(),
        "halt is durable"
    );

    // No more votes, proposals, or timeouts...
    assert!(votes(&solo.propose(&chain[1])).is_empty());
    for _ in 0..3 {
        let effects = solo.input(Input::TimerExpired(sagittarius_types::TimerId::new(1)));
        assert!(effects.is_empty());
    }
    // ...but sync requests are still served.
    let request = SyncRequest {
        request_id: RequestId::new(5),
        kind: SyncKind::Ancestors {
            block_id: chain[0].id(),
            max: 4,
        },
    };
    let effects = solo.deliver(ConsensusMsg::SyncRequest(request));
    let Some(Effect::Send {
        msg: ConsensusMsg::SyncResponse(response),
        ..
    }) = effects.first()
    else {
        panic!("expected a sync response, got {effects:?}");
    };
    assert_eq!(response.blocks, vec![chain[0].to_block()]);
}

/// H1 holds across a restart (verification review, 2026-11-10): a node
/// restarted from a journal that holds a halt says so at start, arms no
/// timer, and neither proposes, votes, nor times out in any later view,
/// though it leads some of them; it still answers sync. A leader halted
/// before the restart proposes nothing either. The near miss: the same
/// node, not halted, does propose in those views.
#[test]
fn a_halt_survives_a_restart_and_a_halted_leader_never_proposes() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let validator = net.block_validator();
    let leaders = Leaders(&net);
    let chain = net.chain(8);
    let me = net.leader_index(Round::new(4));
    let proposes = |effects: &[Effect]| {
        effects.iter().any(|e| {
            matches!(
                e,
                Effect::RequestBatch { .. } | Effect::Broadcast(ConsensusMsg::Proposal(_))
            ) || matches!(e, Effect::SignAuthorized(d) if matches!(d.authorization(), Authorization::Proposal(_)))
        })
    };
    let arms = |effects: &[Effect]| effects.iter().any(|e| matches!(e, Effect::ArmTimer { .. }));
    let halt = |solo: &mut Solo<'_>| {
        for byte in [1, 2] {
            solo.deliver(ConsensusMsg::SyncResponse(SyncResponse {
                request_id: RequestId::new(900),
                blocks: Vec::new(),
                tip_qc: Some(net.full_qc(Round::new(50), BlockId::new(Digest::new([byte; 32])))),
                certificates: Vec::new(),
            }));
        }
        assert!(solo.state.halt().is_some());
    };

    // Near miss: not halted, this node proposes in a view it leads.
    let mut control = Solo::new(&net, &validator, &leaders, me);
    assert!(
        chain.iter().any(|block| proposes(&control.propose(block))),
        "the control run proposes"
    );

    // Halted before any of these views: no proposal, vote, or timer.
    let mut solo = Solo::new(&net, &validator, &leaders, me);
    halt(&mut solo);
    for block in &chain {
        let effects = solo.propose(block);
        assert!(!proposes(&effects) && votes(&effects).is_empty() && !arms(&effects));
    }

    // Restarted from the journal: still halted.
    let effects = solo.restart();
    assert!(
        matches!(effects.first(), Some(Effect::Halted(_))),
        "{effects:?}"
    );
    assert!(!arms(&effects));
    assert!(solo.state.halt().is_some());
    let view = solo.state.current_view();
    for block in &chain {
        let effects = solo.propose(block);
        assert!(!proposes(&effects) && votes(&effects).is_empty() && !arms(&effects));
    }
    assert_eq!(solo.state.current_view(), view, "no view change");
    let effects = solo.deliver(ConsensusMsg::SyncRequest(SyncRequest {
        request_id: RequestId::new(5),
        kind: SyncKind::Ancestors {
            block_id: chain[0].id(),
            max: 4,
        },
    }));
    assert!(
        matches!(
            effects.first(),
            Some(Effect::Send { msg: ConsensusMsg::SyncResponse(r), .. }) if r.blocks == vec![chain[0].to_block()]
        ),
        "{effects:?}"
    );
}

/// N1 and P1a through the reducer (verification review, 2026-11-10): the
/// leader of view 3, entered by `TC_2` with `high_qc = QC_1`, waits; a
/// `NewView` carrying a forged, sub-quorum, or not-below-view `QC_2` changes
/// nothing, and a valid one raises `high_qc` and lets it propose at once,
/// asking for a payload that continues B2's chain.
#[test]
fn a_valid_new_view_ends_the_leader_wait_and_invalid_ones_are_ignored() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let validator = net.block_validator();
    let leaders = Leaders(&net);
    let chain = net.chain(2);
    let me = net.leader_index(Round::new(3));
    let mut solo = Solo::new(&net, &validator, &leaders, me);
    for block in &chain {
        solo.propose(block);
    }
    let requests = |effects: &[Effect]| {
        effects
            .iter()
            .any(|e| matches!(e, Effect::RequestBatch { .. }))
    };
    let effects = solo.deliver(ConsensusMsg::TimeoutCertificate(net.full_tc(Round::new(2))));
    assert_eq!(solo.state.current_view(), Round::new(3));
    assert_eq!(solo.state.tree().high_qc().view(), Round::new(1));
    assert!(!requests(&effects), "entered by TC: the leader waits");

    let qc2 = net.full_qc(Round::new(2), chain[1].id());
    let mut forged = qc2.clone();
    let CertificateProof::Individual(signatures) = &mut forged.proof;
    signatures.swap(0, 1);
    let weak = net.qc(Round::new(2), chain[1].id(), [0, 1]);
    let new_view = |view: u64, qc| {
        ConsensusMsg::NewView(NewView {
            view: Round::new(view),
            high_qc: ParentCertificate::Quorum(qc),
        })
    };
    for invalid in [
        new_view(3, forged),
        new_view(3, weak),
        new_view(2, qc2.clone()),
    ] {
        assert!(!requests(&solo.deliver(invalid)));
        assert_eq!(solo.state.tree().high_qc().view(), Round::new(1));
    }
    let effects = solo.deliver(new_view(3, qc2));
    let parents: Vec<BlockId> = effects
        .iter()
        .filter_map(|e| match e {
            Effect::RequestBatch { parent, .. } => Some(*parent),
            _ => None,
        })
        .collect();
    // D-144: the request names the block the proposal extends, so the
    // mempool can continue that chain.
    assert_eq!(parents, [chain[1].id()], "P1a: propose at once, on B2");
    assert_eq!(solo.state.tree().high_qc().view(), Round::new(2));
}

/// Duplicate finality across a restart (verification review, 2026-11-10): a
/// node restarted at its finalized tip B2 sees `QC_3`, whose C1 tip is B2
/// itself, and must not persist that again (an empty batch); B5's
/// certificate then commits exactly B3. The only direct test of C1's
/// "already final" guard (removing it otherwise fails just the cluster
/// crash sweep).
#[test]
fn a_node_restarted_at_its_finalized_tip_does_not_finalize_it_again() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let validator = net.block_validator();
    let leaders = Leaders(&net);
    let chain = net.chain(5);
    let mut solo = Solo::new(&net, &validator, &leaders, follower(&net));
    for block in &chain[..4] {
        solo.propose(block);
    }
    assert_eq!(solo.finalized(), vec![chain[0].id(), chain[1].id()]);
    solo.persist_finality();
    let batches = |effects: &[Effect]| -> Vec<Vec<BlockId>> {
        effects
            .iter()
            .filter_map(|e| match e {
                Effect::PersistFinality { record, .. } => {
                    Some(record.blocks.iter().map(ValidatedBlock::id).collect())
                }
                _ => None,
            })
            .collect()
    };

    let effects = solo.restart_at(chain[1].as_parent());
    assert!(batches(&effects).is_empty());
    for block in &chain[2..4] {
        // B4 carries QC_3: C1 on B3 names B2, already final.
        assert_eq!(batches(&solo.propose(block)), Vec::<Vec<BlockId>>::new());
    }
    let effects = solo.propose(&chain[4]);
    assert_eq!(batches(&effects), vec![vec![chain[2].id()]]);
}

/// Bounded vote buffer (verification review, 2026-11-10): votes are kept only
/// for views up to `VOTE_WINDOW` above the current one, so a flood of votes
/// for far-future views cannot grow a node's memory. Near miss: votes inside
/// the window are kept, once per validator and view.
#[test]
fn votes_beyond_the_window_are_not_kept() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let validator = net.block_validator();
    let leaders = Leaders(&net);
    let mut solo = Solo::new(&net, &validator, &leaders, follower(&net));
    let current = solo.state.current_view().get();
    let beyond = current + VOTE_WINDOW + 1;
    let flood = |solo: &mut Solo<'_>, views: std::ops::Range<u64>| {
        for view in views {
            let block = BlockId::new(Digest::new([u8::try_from(view % 251).unwrap(); 32]));
            for i in 0..4 {
                solo.deliver(ConsensusMsg::Vote(net.vote(i, Round::new(view), block)));
            }
        }
    };
    flood(&mut solo, beyond..2_000);
    assert_eq!(solo.state.buffered_votes(), 0, "nothing beyond the window");
    flood(&mut solo, current..beyond);
    let kept = solo.state.buffered_votes();
    assert_eq!(kept, 4 * usize::try_from(beyond - current).unwrap());
    flood(&mut solo, current..beyond);
    assert_eq!(solo.state.buffered_votes(), kept, "duplicates add nothing");
    assert_eq!(solo.state.current_view().get(), current);
}

#[test]
fn sync_requests_are_answered_from_the_tree() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let validator = net.block_validator();
    let leaders = Leaders(&net);
    let chain = net.chain(4);
    let mut solo = Solo::new(&net, &validator, &leaders, follower(&net));
    for block in &chain {
        solo.propose(block);
    }
    let ask = |kind| {
        ConsensusMsg::SyncRequest(SyncRequest {
            request_id: RequestId::new(7),
            kind,
        })
    };
    let answer = |effects: Vec<Effect>| match effects.into_iter().next() {
        Some(Effect::Send {
            msg: ConsensusMsg::SyncResponse(r),
            ..
        }) => r,
        other => panic!("no sync response: {other:?}"),
    };
    let ancestors = answer(solo.deliver(ask(SyncKind::Ancestors {
        block_id: chain[3].id(),
        max: 3,
    })));
    assert_eq!(
        ancestors.blocks,
        vec![
            chain[3].to_block(),
            chain[2].to_block(),
            chain[1].to_block()
        ]
    );
    assert_eq!(ancestors.request_id, RequestId::new(7));
    let tip = ancestors
        .tip_qc
        .expect("block 2 is certified by block 3's justify");
    assert_eq!(tip.block_id, chain[1].id());

    // Committed range: blocks 1 and 2 are final once their finality persists.
    let commits: Vec<_> = solo
        .state
        .clone()
        .tree()
        .commit_path(&chain[1].id())
        .unwrap();
    assert_eq!(commits.len(), 2);
    let pending = solo.input(Input::FinalityPersisted(sagittarius_types::CommitId::new(
        1,
    )));
    assert!(
        pending
            .iter()
            .any(|e| matches!(e, Effect::ApplyCommitted { .. }))
    );
    solo.input(Input::FinalityPersisted(sagittarius_types::CommitId::new(
        2,
    )));
    // D-66: committed ranges must end in a commit proof, which only storage
    // keeps, so the reducer hands them to the runtime.
    let request = SyncRequest {
        request_id: RequestId::new(7),
        kind: SyncKind::Committed {
            from_height: Height::new(1),
            max: 10,
        },
    };
    let effects = solo.deliver(ConsensusMsg::SyncRequest(request));
    assert!(
        matches!(
            &effects[..],
            [Effect::ServeCommitted { request: r, .. }] if *r == request
        ),
        "{effects:?}"
    );
}

/// C1 near miss: block `c` at round 4 is justified by `QC_2` (the view-3
/// leader failed), so `c` and its parent are not in consecutive views. A QC
/// for `c` must not commit block 2; block 2's own certificate (`c`'s justify)
/// together with block 2's justify `QC_1` commits block 1 only.
#[test]
fn a_certified_child_in_a_nonconsecutive_view_does_not_commit_its_parent() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let validator = net.block_validator();
    let leaders = Leaders(&net);
    let chain = net.chain(2);
    let mut solo = Solo::new(&net, &validator, &leaders, follower(&net));
    solo.propose(&chain[0]);
    solo.propose(&chain[1]);
    // TC_3 lets view 4 start from QC_2.
    solo.deliver(ConsensusMsg::TimeoutCertificate(net.full_tc(Round::new(2))));
    solo.deliver(ConsensusMsg::TimeoutCertificate(net.full_tc(Round::new(3))));
    let parent = chain[1].as_parent();
    let justify =
        sagittarius_types::ParentCertificate::Quorum(net.full_qc(chain[1].round(), chain[1].id()));
    let c = net.block(
        &parent,
        justify,
        Round::new(4),
        sagittarius_types::Payload::new(vec![vec![4]]),
    );
    let c = net.block_validator().validate_block(c, &parent).unwrap();
    let proposal = net.proposal(c.to_block(), Some(net.full_tc(Round::new(3))));
    let mut effects = solo.deliver(ConsensusMsg::Proposal(Box::new(proposal)));
    // A QC for c arrives (say, from sync).
    effects.extend(solo.deliver(ConsensusMsg::SyncResponse(SyncResponse {
        request_id: RequestId::new(901),
        blocks: Vec::new(),
        tip_qc: Some(net.full_qc(c.round(), c.id())),
        certificates: Vec::new(),
    })));
    let finalized: Vec<BlockId> = effects
        .iter()
        .filter_map(|e| match e {
            Effect::PersistFinality { record, .. } => Some(record.blocks.clone()),
            _ => None,
        })
        .flatten()
        .map(|b| b.id())
        .collect();
    assert_eq!(finalized, vec![chain[0].id()], "only block 1 is final");
    assert_eq!(solo.state.tree().len(), 3);
}

/// Finality batches apply strictly in order: an acknowledgment for a later
/// batch while an earlier one is still pending applies nothing.
#[test]
fn finality_acknowledged_out_of_order_waits_for_the_earlier_batch() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let validator = net.block_validator();
    let leaders = Leaders(&net);
    let chain = net.chain(4);
    let mut solo = Solo::new(&net, &validator, &leaders, follower(&net));
    let mut commits = Vec::new();
    for block in &chain {
        for effect in solo.propose(block) {
            if let Effect::PersistFinality { commit, record } = effect {
                commits.push((commit, record.blocks[0].id()));
            }
        }
    }
    assert_eq!(
        commits.iter().map(|(_, b)| *b).collect::<Vec<_>>(),
        vec![chain[0].id(), chain[1].id()]
    );
    let applied = |effects: Vec<Effect>| -> Vec<BlockId> {
        effects
            .into_iter()
            .filter_map(|e| match e {
                Effect::ApplyCommitted { blocks, .. } => Some(blocks),
                _ => None,
            })
            .flatten()
            .map(|b| b.id())
            .collect()
    };
    assert!(applied(solo.input(Input::FinalityPersisted(commits[1].0))).is_empty());
    assert_eq!(
        applied(solo.input(Input::FinalityPersisted(commits[0].0))),
        vec![chain[0].id()]
    );
    assert_eq!(
        applied(solo.input(Input::FinalityPersisted(commits[1].0))),
        vec![chain[1].id()]
    );
}

/// D-69: a timeout carries its sender's `high_qc`, outside the signature.
/// A node that never saw that QC (its carrier was lost before GST) runs T1
/// on it and enters the next view, so it can join the sender's timeout.
#[test]
fn a_timeout_carrying_a_higher_qc_pulls_a_lagging_node_forward() {
    use sagittarius_types::{ParentCertificate, TimeoutMsg};
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let validator = net.block_validator();
    let leaders = Leaders(&net);
    let chain = net.chain(5);
    let me = follower(&net);
    let sender = (me + 1) % net.len();
    let mut solo = Solo::new(&net, &validator, &leaders, me);
    assert_eq!(solo.state.current_view(), Round::new(1));

    // Without a QC, a single timeout for a later view moves nothing.
    solo.deliver(ConsensusMsg::Timeout(TimeoutMsg {
        timeout: net.timeout(sender, Round::new(5)),
        high_qc: ParentCertificate::Genesis,
    }));
    assert_eq!(solo.state.current_view(), Round::new(1));

    // A forged QC is ignored too.
    let mut forged = net.full_qc(chain[3].round(), chain[3].id());
    forged.block_id = chain[2].id();
    solo.deliver(ConsensusMsg::Timeout(TimeoutMsg {
        timeout: net.timeout(sender, Round::new(5)),
        high_qc: ParentCertificate::Quorum(forged),
    }));
    assert_eq!(solo.state.current_view(), Round::new(1));

    let qc4 = net.full_qc(chain[3].round(), chain[3].id());
    let effects = solo.deliver(ConsensusMsg::Timeout(TimeoutMsg {
        timeout: net.timeout(sender, Round::new(5)),
        high_qc: ParentCertificate::Quorum(qc4),
    }));
    assert_eq!(solo.state.current_view(), Round::new(5));
    assert_eq!(solo.state.pacemaker().high_qc_view(), Round::new(4));
    // The certified block is unknown, so it is fetched.
    assert!(effects.iter().any(
        |e| matches!(e, Effect::FetchAncestors { block_id, .. } if *block_id == chain[3].id())
    ));
}
