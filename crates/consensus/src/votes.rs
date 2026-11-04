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
    /// Adds a verified vote; `false` if its voter already voted in its view
    /// or is not in the set. Votes after a quorum are kept too, for a full
    /// QC (D-103), and votes for blocks not known yet wait for them (D-102).
    pub(crate) fn add(&mut self, vote: VerifiedVote, set: &ValidatorSet) -> bool {
        let Some(validator) = set.get(vote.index()) else {
            return false;
        };
        let view = self.views.entry(vote.view()).or_default();
        if view.voters.contains_key(&vote.index()) {
            return false;
        }
        view.voters.insert(vote.index(), vote.block_id());
        let (power, votes) = view.blocks.entry(vote.block_id()).or_default();
        *power += u128::from(validator.voting_power().get());
        votes.push(vote);
        true
    }

    /// Whether this node formed a certificate in `view`.
    pub(crate) fn is_formed(&self, view: Round) -> bool {
        self.views.get(&view).is_some_and(|v| v.formed)
    }

    pub(crate) fn mark_formed(&mut self, view: Round) {
        self.views.entry(view).or_default().formed = true;
    }

    /// Every vote kept for `block` in `view`, if they reach quorum power.
    pub(crate) fn all(
        &self,
        view: Round,
        block: &BlockId,
        set: &ValidatorSet,
    ) -> Option<Vec<VerifiedVote>> {
        let (power, votes) = self.views.get(&view)?.blocks.get(block)?;
        (*power >= set.quorum()).then(|| votes.clone())
    }

    /// The set indices of [`VoteCollector::all`]'s voters.
    pub(crate) fn voters(
        &self,
        view: Round,
        block: &BlockId,
        set: &ValidatorSet,
    ) -> Option<std::collections::BTreeSet<usize>> {
        self.all(view, block, set)
            .map(|votes| votes.iter().map(VerifiedVote::index).collect())
    }

    /// E1: drops collectors below the new view.
    pub(crate) fn reset_below(&mut self, view: Round) {
        self.views = self.views.split_off(&view);
    }

    pub(crate) fn len(&self) -> usize {
        self.views.values().map(|v| v.voters.len()).sum()
    }
}
