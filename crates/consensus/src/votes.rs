//! Vote collection for the views this node leads next (Q1).

use std::collections::BTreeMap;

use sagittarius_types::{BlockId, Round, ValidatorSet, VerifiedVote};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct ViewVotes {
    /// The block each voter voted for; a second vote in the view is ignored.
    voters: BTreeMap<usize, BlockId>,
    /// Votes and their power, per block.
    blocks: BTreeMap<BlockId, (u128, Vec<VerifiedVote>)>,
    /// A certificate was formed for this view.
    formed: bool,
}

/// Votes per view, bounded by the reducer to a small window of views.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct VoteCollector {
    views: BTreeMap<Round, ViewVotes>,
}

impl VoteCollector {
    /// Adds a verified vote. Returns the votes for its block the first time
    /// they reach quorum power in its view; never again for that view.
    pub(crate) fn add(
        &mut self,
        vote: VerifiedVote,
        set: &ValidatorSet,
    ) -> Option<Vec<VerifiedVote>> {
        let validator = set.get(vote.index())?;
        let view = self.views.entry(vote.view()).or_default();
        if view.formed || view.voters.contains_key(&vote.index()) {
            return None;
        }
        view.voters.insert(vote.index(), vote.block_id());
        let (power, votes) = view.blocks.entry(vote.block_id()).or_default();
        *power += u128::from(validator.voting_power().get());
        votes.push(vote);
        if *power >= set.quorum() {
            view.formed = true;
            return Some(votes.clone());
        }
        None
    }

    /// E1: drops collectors below the new view.
    pub(crate) fn reset_below(&mut self, view: Round) {
        self.views = self.views.split_off(&view);
    }

    pub(crate) fn len(&self) -> usize {
        self.views.values().map(|v| v.voters.len()).sum()
    }
}
