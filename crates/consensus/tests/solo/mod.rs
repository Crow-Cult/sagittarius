//! One validator's reducer with a runtime that completes journal writes and
//! signatures at once. Keeps every effect and every signature it produced, so
//! traces can assemble certificates from what honest reducers actually signed.

#![allow(dead_code, unreachable_pub)]

use sagittarius_consensus::{ConsensusState, Effect, Engine, Input, TreeLimits};
use sagittarius_crypto::{Blake3Hasher, Ed25519Verifier};
use sagittarius_pacemaker::TimerKind;
use sagittarius_safety::{Authorization, SafetyConfig, SafetyRecord, SafetyRules};
use sagittarius_testkit::TestNetwork;
use sagittarius_testkit::mocks::MemoryJournal;
use sagittarius_types::{
    BlockId, CommitId, ConsensusMsg, EpochNumber, Millis, RequestId, Round, SafetyJournal,
    SignatureBytes, SyncResponse, Timeout, TimeoutCertificate, ValidatedBlock, Vote,
};

use crate::harness::{Leaders, Validator};

pub struct Solo<'a> {
    pub net: &'a TestNetwork,
    pub me: usize,
    pub engine: Engine<Blake3Hasher, Ed25519Verifier, Leaders<'a>>,
    pub state: ConsensusState,
    pub journal: MemoryJournal<Vec<u8>>,
    /// Every statement signed, with its signature, in order.
    pub signed: Vec<(Authorization, SignatureBytes)>,
    /// Every effect, in order.
    pub history: Vec<Effect>,
    /// The clock reading handed in with every message (D-156).
    pub clock: Millis,
}

impl<'a> Solo<'a> {
    pub fn new(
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
            engine: Engine::new(validator, *leaders),
            state,
            journal: MemoryJournal::new(),
            signed: Vec::new(),
            history: Vec::new(),
            clock: Millis::ZERO,
        };
        solo.input(Input::Start);
        solo
    }

    /// Crashes and restarts from the durable journal at genesis (no finalized
    /// blocks are kept), returning the effects of `Start`.
    pub fn restart(&mut self) -> Vec<Effect> {
        self.restart_at(self.net.genesis_parent())
    }

    /// Crashes and restarts from the durable journal, rooted at the finalized
    /// block `committed` as a node's store would root it; blocks above it are
    /// not kept. Returns the effects of `Start`.
    pub fn restart_at(&mut self, committed: sagittarius_types::ParentRef) -> Vec<Effect> {
        self.journal = self.journal.restart();
        let records: Vec<_> = self
            .journal
            .recover()
            .unwrap()
            .into_iter()
            .map(|(sequence, bytes)| (sequence, SafetyRecord::from_bytes(&bytes).unwrap()))
            .collect();
        let config =
            SafetyConfig::new(*self.net.context(), self.net.set(), self.net.id(self.me)).unwrap();
        let recovered = SafetyRules::recover(config, &self.net.cert_verifier(), &records).unwrap();
        self.state = ConsensusState::new(
            recovered,
            self.net.genesis().genesis_id(),
            committed,
            *self.net.genesis().timing(),
            TreeLimits::for_protocol(self.net.genesis().limits()),
        )
        .unwrap();
        self.input(Input::Start)
    }

    pub fn input(&mut self, input: Input) -> Vec<Effect> {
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
                        self.signed.push((*durable.authorization(), signature));
                        queue.insert(0, Input::SignatureReady(durable.id(), signature));
                    }
                    _ => {}
                }
                all.push(effect);
            }
        }
        self.history.extend(all.iter().cloned());
        all
    }

    pub fn deliver(&mut self, msg: ConsensusMsg) -> Vec<Effect> {
        let from = self.net.id((self.me + 1) % self.net.len());
        let now = self.clock;
        self.input(Input::Message { from, msg, now })
    }

    /// The leader-signed proposal of `block`, without entry TC.
    pub fn propose(&mut self, block: &ValidatedBlock) -> Vec<Effect> {
        self.propose_with(block, None)
    }

    pub fn propose_with(
        &mut self,
        block: &ValidatedBlock,
        entry_tc: Option<TimeoutCertificate>,
    ) -> Vec<Effect> {
        let proposal = self.net.proposal(block.to_block(), entry_tc);
        self.deliver(ConsensusMsg::Proposal(Box::new(proposal)))
    }

    /// Delivers a QC the way sync would (as a response's `tip_qc`).
    pub fn observe_qc(&mut self, qc: sagittarius_types::QuorumCertificate) -> Vec<Effect> {
        self.deliver(ConsensusMsg::SyncResponse(SyncResponse {
            request_id: RequestId::new(u64::MAX),
            blocks: Vec::new(),
            tip_qc: Some(qc),
            certificates: Vec::new(),
        }))
    }

    /// Fires the current view's timer (O1).
    pub fn fire_view_timer(&mut self) -> Vec<Effect> {
        let view = self.state.current_view();
        let timer = self
            .state
            .pacemaker()
            .timers()
            .find(|(_, k)| *k == TimerKind::View(view))
            .map(|(id, _)| id)
            .expect("view timer armed");
        self.input(Input::TimerExpired(timer))
    }

    /// Acknowledges every pending finality batch, in order.
    pub fn persist_finality(&mut self) -> Vec<Effect> {
        let commits: Vec<CommitId> = self
            .history
            .iter()
            .filter_map(|e| match e {
                Effect::PersistFinality { commit, .. } => Some(*commit),
                _ => None,
            })
            .collect();
        let mut all = Vec::new();
        for commit in commits {
            all.extend(self.input(Input::FinalityPersisted(commit)));
        }
        all
    }

    /// The vote this validator signed in `view`, as sent on the wire.
    pub fn vote_in(&self, view: u64) -> Option<Vote> {
        self.signed.iter().find_map(|(a, signature)| match a {
            Authorization::Vote(s) if s.view.get() == view => Some(Vote {
                epoch: EpochNumber::ZERO,
                view: s.view,
                block_id: s.block_id,
                voter: self.net.id(self.me),
                signature: *signature,
            }),
            _ => None,
        })
    }

    pub fn timeout_in(&self, view: u64) -> Option<Timeout> {
        self.signed.iter().find_map(|(a, signature)| match a {
            Authorization::Timeout(s) if s.view.get() == view => Some(Timeout {
                epoch: EpochNumber::ZERO,
                view: s.view,
                sender: self.net.id(self.me),
                signature: *signature,
            }),
            _ => None,
        })
    }

    /// Every block this node handed to finality, in order.
    pub fn finalized(&self) -> Vec<BlockId> {
        self.history
            .iter()
            .filter_map(|e| match e {
                Effect::PersistFinality { record, .. } => Some(record.blocks.clone()),
                _ => None,
            })
            .flatten()
            .map(|b| b.id())
            .collect()
    }

    pub fn halted(&self) -> bool {
        self.history.iter().any(|e| matches!(e, Effect::Halted(_)))
    }

    pub fn locked_view(&self) -> u64 {
        self.state.safety().durable().locked_qc().view().get()
    }
}

/// Votes the effects authorize (from the safety records they persist).
pub fn votes(effects: &[Effect]) -> Vec<(Round, BlockId)> {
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

/// A node that leads none of rounds 1..=5, so proposals come from others.
pub fn follower(net: &TestNetwork) -> usize {
    (0..net.len())
        .find(|&i| (1..=5).all(|v| net.leader_index(Round::new(v)) != i))
        .unwrap_or((net.leader_index(Round::new(1)) + 1) % net.len())
}
