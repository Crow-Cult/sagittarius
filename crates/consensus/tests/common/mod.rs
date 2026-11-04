//! Signed block and proposal fixtures over a test network.

#![allow(dead_code, unreachable_pub)]

use sagittarius_consensus::reputation::on_track_leader;
use sagittarius_consensus::{BlockTree, ChainMeta, ProposerRule, TreeEvents, TreeLimits};
use sagittarius_pacemaker::LeaderSchedule;
use sagittarius_testkit::TestNetwork;
use sagittarius_types::{
    Block, BlockId, ParentCertificate, ParentRef, Payload, Proposal, Round, ValidatedBlock,
    ValidatorId, VerifiedQc,
};

pub fn r(view: u64) -> Round {
    Round::new(view)
}

/// The genesis schedule (D-13, D-104) of a test network.
pub struct NetLeaders<'a>(pub &'a TestNetwork);

impl LeaderSchedule for NetLeaders<'_> {
    fn leader(&self, view: Round) -> ValidatorId {
        self.0.id(self.0.leader_index(view))
    }

    fn leader_among(&self, view: Round, eligible: &[bool]) -> Option<ValidatorId> {
        self.0
            .genesis()
            .leader_among(view, eligible)
            .map(sagittarius_types::Validator::id)
    }
}

/// D-102 proposal validity over a test network.
pub struct NetRule<'a>(pub &'a TestNetwork);

impl ProposerRule for NetRule<'_> {
    fn d13(&self, view: Round) -> ValidatorId {
        NetLeaders(self.0).leader(view)
    }

    fn on_track(&self, view: Round, parent: &ChainMeta) -> ValidatorId {
        on_track_leader(&NetLeaders(self.0), self.0.set(), view, parent)
    }

    fn backup(&self, view: Round) -> ValidatorId {
        sagittarius_consensus::reputation::backup_leader(&NetLeaders(self.0), self.0.set(), view)
    }
}

pub struct Fx<'a> {
    pub net: &'a TestNetwork,
    /// Happy-path chain: `chain[i]` is at round and height `i + 1`.
    pub chain: Vec<ValidatedBlock>,
}

impl<'a> Fx<'a> {
    pub fn new(net: &'a TestNetwork, len: u64) -> Self {
        Self {
            net,
            chain: net.chain(len),
        }
    }

    pub fn at(&self, round: u64) -> &ValidatedBlock {
        &self.chain[usize::try_from(round - 1).unwrap()]
    }

    pub fn tree(&self) -> BlockTree {
        self.tree_with(TreeLimits::for_protocol(self.net.genesis().limits()))
    }

    pub fn tree_with(&self, limits: TreeLimits) -> BlockTree {
        BlockTree::new(self.net.genesis().genesis_id(), limits)
    }

    pub fn leader(&self, round: Round) -> ValidatorId {
        self.net.id(self.net.leader_index(round))
    }

    /// A child of `parent` (genesis if `None`) at `round`, justified by a full
    /// QC for the parent. `tag` distinguishes siblings.
    pub fn child(&self, parent: Option<&ValidatedBlock>, round: u64, tag: u8) -> ValidatedBlock {
        let (parent_ref, justify) = match parent {
            None => (self.net.genesis_parent(), ParentCertificate::Genesis),
            Some(p) => (
                p.as_parent(),
                ParentCertificate::Quorum(self.net.full_qc(p.round(), p.id())),
            ),
        };
        let block = self.net.block(
            &parent_ref,
            justify,
            r(round),
            Payload::new(vec![vec![tag]]),
        );
        self.net
            .block_validator()
            .validate_block(block, &parent_ref)
            .unwrap()
    }

    /// The leader-signed proposal for `block`, with the entry TC its round needs.
    pub fn proposal(&self, block: &ValidatedBlock) -> Proposal {
        let round = block.round();
        let entry_tc = (block.justify().view().checked_next() != Some(round))
            .then(|| self.net.full_tc(Round::new(round.get() - 1)));
        self.net.proposal(block.to_block(), entry_tc)
    }

    pub fn propose(&self, tree: &mut BlockTree, block: &ValidatedBlock) -> TreeEvents {
        tree.receive_proposal(
            self.proposal(block),
            &NetRule(self.net),
            &self.net.block_validator(),
        )
    }

    pub fn fetched(&self, tree: &mut BlockTree, blocks: &[&ValidatedBlock]) -> TreeEvents {
        let raw: Vec<Block> = blocks.iter().map(|b| b.to_block()).collect();
        tree.receive_fetched(raw, &NetRule(self.net), &self.net.block_validator())
    }

    pub fn qc(&self, block: &ValidatedBlock) -> VerifiedQc {
        self.net
            .cert_verifier()
            .verify_qc(&self.net.full_qc(block.round(), block.id()))
            .unwrap()
    }

    pub fn observe(&self, tree: &mut BlockTree, block: &ValidatedBlock) -> TreeEvents {
        tree.observe_qc(&self.qc(block))
    }

    /// Stores chain blocks `1..=n` through proposals.
    pub fn grow(&self, tree: &mut BlockTree, n: u64) {
        for v in 1..=n {
            let events = self.propose(tree, self.at(v));
            assert_eq!(events.inserted, vec![self.at(v).id()], "{events:?}");
        }
    }
}

pub fn ids(blocks: &[&ValidatedBlock]) -> Vec<BlockId> {
    blocks.iter().map(|b| b.id()).collect()
}

pub fn rejections(events: &TreeEvents) -> Vec<String> {
    events
        .rejected
        .iter()
        .map(|(_, r)| format!("{r:?}"))
        .collect()
}

pub fn parent(block: &ValidatedBlock) -> ParentRef {
    block.as_parent()
}
