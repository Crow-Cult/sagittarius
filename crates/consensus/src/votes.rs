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

#[cfg(test)]
mod tests {
    use super::*;
    use sagittarius_testkit::TestNetwork;
    use sagittarius_types::{Digest, VerifiedVote};

    fn block(byte: u8) -> BlockId {
        BlockId::new(Digest::new([byte; 32]))
    }

    fn vote(net: &TestNetwork, index: usize, view: u64, block_id: BlockId) -> VerifiedVote {
        net.cert_verifier()
            .verify_vote(&net.vote(index, Round::new(view), block_id))
            .unwrap()
    }

    /// Canonical indices sorted by power, lightest first.
    fn by_power(net: &TestNetwork) -> Vec<usize> {
        let mut indices: Vec<usize> = (0..net.len()).collect();
        indices.sort_by_key(|&i| net.power(i));
        indices
    }

    #[test]
    fn a_voter_counts_once_per_view_even_for_another_block() {
        let net = TestNetwork::new(&[1, 1, 1, 1]);
        let set = net.set();
        let mut votes = VoteCollector::default();
        assert!(votes.add(vote(&net, 0, 3, block(1)), set));
        // The same vote again, and an equivocating vote for another block.
        assert!(!votes.add(vote(&net, 0, 3, block(1)), set));
        assert!(!votes.add(vote(&net, 0, 3, block(2)), set));
        assert_eq!(votes.len(), 1);
        assert!(votes.add(vote(&net, 1, 3, block(1)), set));
        assert_eq!(votes.all(Round::new(3), &block(1), set), None, "2 of 3");
        assert_eq!(votes.all(Round::new(3), &block(2), set), None);
        // The equivocator's second vote never reached block 2.
        assert!(votes.add(vote(&net, 2, 3, block(2)), set));
        assert_eq!(votes.all(Round::new(3), &block(2), set), None);
        // A voter counts again in another view.
        assert!(votes.add(vote(&net, 0, 4, block(1)), set));
        assert_eq!(votes.len(), 4);
    }

    #[test]
    fn quorum_is_power_per_block_reached_exactly_at_the_threshold() {
        // W = 10, quorum 7.
        let net = TestNetwork::new(&[1, 2, 3, 4]);
        let set = net.set();
        let [p1, p2, p3, p4] = <[usize; 4]>::try_from(by_power(&net)).unwrap();
        let mut votes = VoteCollector::default();
        // Three voters by count, 6 by power: no quorum.
        for i in [p1, p2, p3] {
            assert!(votes.add(vote(&net, i, 5, block(1)), set));
        }
        assert_eq!(votes.all(Round::new(5), &block(1), set), None);
        // The heaviest alone splits off to another block: neither has 7.
        assert!(votes.add(vote(&net, p4, 5, block(2)), set));
        assert_eq!(votes.all(Round::new(5), &block(2), set), None);

        let mut votes = VoteCollector::default();
        for i in [p3, p4] {
            assert!(votes.add(vote(&net, i, 5, block(1)), set));
        }
        let quorum = votes.all(Round::new(5), &block(1), set).expect("7 of 10");
        assert_eq!(quorum.len(), 2);
        assert_eq!(
            votes.voters(Round::new(5), &block(1), set),
            Some([p3, p4].into_iter().collect())
        );
        // Later votes are kept for a fuller certificate (D-103).
        assert!(votes.add(vote(&net, p1, 5, block(1)), set));
        assert_eq!(
            votes.all(Round::new(5), &block(1), set).map(|v| v.len()),
            Some(3)
        );
    }

    #[test]
    fn views_below_a_reset_are_dropped() {
        let net = TestNetwork::new(&[1, 1, 1, 1]);
        let set = net.set();
        let mut votes = VoteCollector::default();
        for view in [2, 3, 4] {
            for i in 0..3 {
                assert!(votes.add(vote(&net, i, view, block(1)), set));
            }
        }
        votes.mark_formed(Round::new(3));
        votes.reset_below(Round::new(3));
        assert_eq!(votes.all(Round::new(2), &block(1), set), None);
        assert!(votes.all(Round::new(3), &block(1), set).is_some());
        assert!(votes.is_formed(Round::new(3)));
        assert_eq!(votes.len(), 6);
        // A dropped view starts again from nothing.
        assert!(votes.add(vote(&net, 0, 2, block(1)), set));
    }
}
