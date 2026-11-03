//! E2.4: the reducer driven end to end, in a deterministic cluster and as a
//! single node with a synchronous runtime.

mod harness;

use harness::{Cluster, Leaders, NetConfig, Stage, Validator};
use sagittarius_consensus::{ConsensusState, Effect, Engine, Input, TreeLimits};
use sagittarius_crypto::{Blake3Hasher, Ed25519Verifier};
use sagittarius_safety::{Authorization, SafetyConfig, SafetyRules};
use sagittarius_testkit::TestNetwork;
use sagittarius_testkit::mocks::MemoryJournal;
use sagittarius_types::{
    BlockId, ConsensusMsg, Digest, Height, Proposal, RequestId, Round, SafetyJournal, SyncKind,
    SyncRequest, SyncResponse, ValidatedBlock,
};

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

/// One node with a runtime that completes journal writes and signatures at
/// once, collecting every effect in order.
struct Solo<'a> {
    net: &'a TestNetwork,
    me: usize,
    engine: Engine<'a, Blake3Hasher, Ed25519Verifier, Leaders<'a>>,
    state: ConsensusState,
    journal: MemoryJournal<Vec<u8>>,
}

impl<'a> Solo<'a> {
    fn new(
        net: &'a TestNetwork,
        validator: &'a Validator<'a>,
        leaders: &'a Leaders<'a>,
        me: usize,
    ) -> Self {
        let config = SafetyConfig::new(*net.context(), net.set(), net.id(me)).unwrap();
        let recovered = SafetyRules::recover(config, &net.cert_verifier(), &[]).unwrap();
        let state = ConsensusState::new(
            recovered,
            net.genesis().genesis_id(),
            net.genesis_parent(),
            *net.genesis().timing(),
            TreeLimits::for_protocol(net.genesis().limits()),
        )
        .unwrap();
        let mut solo = Self {
            net,
            me,
            engine: Engine::new(validator, leaders),
            state,
            journal: MemoryJournal::new(),
        };
        solo.input(Input::Start);
        solo
    }

    fn input(&mut self, input: Input) -> Vec<Effect> {
        let mut all = Vec::new();
        let mut queue = vec![input];
        while let Some(input) = queue.pop() {
            for effect in self.engine.step(&mut self.state, input) {
                match &effect {
                    Effect::PersistSafety { intent, record } => {
                        let sequence = self.journal.append(record.to_bytes()).unwrap();
                        queue.insert(0, Input::SafetyPersisted(*intent, sequence));
                    }
                    Effect::SignAuthorized(durable) => {
                        let signature = durable.sign_with(self.net.signer(self.me));
                        queue.insert(0, Input::SignatureReady(durable.id(), signature));
                    }
                    _ => {}
                }
                all.push(effect);
            }
        }
        all
    }

    fn deliver(&mut self, msg: ConsensusMsg) -> Vec<Effect> {
        let from = self.net.id((self.me + 1) % self.net.len());
        self.input(Input::Message { from, msg })
    }

    fn propose(&mut self, block: &ValidatedBlock) -> Vec<Effect> {
        let proposal: Proposal = self.net.proposal(block.to_block(), None);
        self.deliver(ConsensusMsg::Proposal(Box::new(proposal)))
    }
}

fn votes(effects: &[Effect]) -> Vec<(Round, BlockId)> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::PersistSafety { record, .. } => match record.authorization {
                Authorization::Vote(s) => Some((s.view, s.block_id)),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// A node that leads none of rounds 1..=4, so proposals come from others.
fn follower(net: &TestNetwork) -> usize {
    (0..net.len())
        .find(|&i| (1..=5).all(|v| net.leader_index(Round::new(v)) != i))
        .unwrap_or((net.leader_index(Round::new(1)) + 1) % net.len())
}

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
    let committed = answer(solo.deliver(ask(SyncKind::Committed {
        from_height: Height::new(1),
        max: 10,
    })));
    assert_eq!(
        committed.blocks,
        vec![chain[0].to_block(), chain[1].to_block()]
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
