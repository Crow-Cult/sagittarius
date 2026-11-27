//! E9.3 (D-218, D-221): equivocation caught in the node.
//!
//! The [`Detector`] remembers the first proposal, vote and state claim each
//! member signed for each slot of the current and previous epoch, as they
//! arrive from the member itself. A second, different statement for a
//! remembered slot is checked: when both verify, the pair is evidence. The
//! detector stores statements unverified (verifying every vote twice would
//! double the loop's signature work) and verifies only on a conflict,
//! replacing a remembered statement that turns out forged.
//!
//! The [`Pool`] holds evidence admitted by execution's own checks, at most
//! one per offender and [`Pool::MAX`] in all. The runtime persists each one
//! before it acts on it, gossips the pool until each is committed, and puts
//! it first in its proposals, after a set change.

use std::collections::{BTreeMap, HashMap, VecDeque};

use sagittarius_types::{ClaimOrBlock, EpochNumber, SignatureBytes, Slot, ValidatorId};

/// D-221: the statements remembered, in all.
pub const CAP: usize = 200_000;

/// One signed statement as received: who signed what for which slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Signed {
    pub epoch: EpochNumber,
    pub signer: ValidatorId,
    pub slot: Slot,
    pub what: ClaimOrBlock,
    pub signature: SignatureBytes,
}

type SlotKey = (EpochNumber, ValidatorId, Slot);

/// D-221: first statements per slot, for the current and previous epoch.
/// Each signer holds at most its share of [`CAP`]; past its share, its own
/// oldest are forgotten first, so no member can push out another's.
#[derive(Debug, Default)]
pub struct Detector {
    seen: HashMap<SlotKey, (ClaimOrBlock, SignatureBytes)>,
    order: HashMap<ValidatorId, VecDeque<SlotKey>>,
}

impl Detector {
    /// Remembers `s` if its slot is new and returns `None`; returns the
    /// remembered statement if it differs from `s`. `share` bounds the
    /// signer's own memory.
    pub fn observe(&mut self, s: &Signed, share: usize) -> Option<(ClaimOrBlock, SignatureBytes)> {
        let key = (s.epoch, s.signer, s.slot);
        if let Some(&(what, signature)) = self.seen.get(&key) {
            return (what != s.what).then_some((what, signature));
        }
        let order = self.order.entry(s.signer).or_default();
        while order.len() >= share.max(1) {
            if let Some(old) = order.pop_front() {
                self.seen.remove(&old);
            }
        }
        order.push_back(key);
        self.seen.insert(key, (s.what, s.signature));
        None
    }

    /// Remembers `s` in place of a statement that did not verify.
    pub fn replace(&mut self, s: &Signed) {
        if let Some(slot) = self.seen.get_mut(&(s.epoch, s.signer, s.slot)) {
            *slot = (s.what, s.signature);
        }
    }

    /// Forgets every epoch before `oldest`.
    pub fn prune(&mut self, oldest: EpochNumber) {
        self.seen.retain(|k, _| k.0 >= oldest);
        for order in self.order.values_mut() {
            order.retain(|k| k.0 >= oldest);
        }
        self.order.retain(|_, o| !o.is_empty());
    }

    pub fn len(&self) -> usize {
        self.seen.len()
    }

    pub fn is_empty(&self) -> bool {
        self.seen.is_empty()
    }
}

/// D-221: evidence admitted, by offender: `ENTRY_EVIDENCE ‖ Evidence`,
/// and whether it is this node's own (detected here, or from a client),
/// which it re-sends until committed.
#[derive(Debug, Default)]
pub struct Pool {
    held: BTreeMap<ValidatorId, (Vec<u8>, bool)>,
}

impl Pool {
    /// D-221: at most this many held.
    pub const MAX: usize = 64;

    pub fn contains(&self, offender: &ValidatorId) -> bool {
        self.held.contains_key(offender)
    }

    /// Holds `entry` against `offender`; false when one is already held or
    /// the pool is full.
    pub fn insert(&mut self, offender: ValidatorId, entry: Vec<u8>, own: bool) -> bool {
        if self.held.len() >= Self::MAX || self.held.contains_key(&offender) {
            return false;
        }
        self.held.insert(offender, (entry, own));
        true
    }

    /// Every entry held, in offender order.
    pub fn entries(&self) -> impl Iterator<Item = (&ValidatorId, &[u8])> {
        self.held.iter().map(|(k, (v, _))| (k, v.as_slice()))
    }

    /// This node's own entries.
    pub fn own(&self) -> impl Iterator<Item = &[u8]> {
        self.held
            .values()
            .filter(|(_, own)| *own)
            .map(|(v, _)| v.as_slice())
    }

    /// Drops what `keep` refuses; returns the offenders dropped.
    pub fn retain(
        &mut self,
        mut keep: impl FnMut(&ValidatorId, &[u8]) -> bool,
    ) -> Vec<ValidatorId> {
        let gone: Vec<ValidatorId> = self
            .held
            .iter()
            .filter(|(k, (v, _))| !keep(k, v))
            .map(|(k, _)| *k)
            .collect();
        for k in &gone {
            self.held.remove(k);
        }
        gone
    }

    pub fn len(&self) -> usize {
        self.held.len()
    }

    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sagittarius_types::{BlockId, Digest, Round};

    fn id(n: u8) -> ValidatorId {
        ValidatorId::new(Digest::new([n; 32]))
    }

    fn vote(epoch: u64, signer: u8, view: u64, block: u8) -> Signed {
        Signed {
            epoch: EpochNumber::new(epoch),
            signer: id(signer),
            slot: Slot::Vote(Round::new(view)),
            what: ClaimOrBlock::Block(BlockId::new(Digest::new([block; 32]))),
            signature: SignatureBytes::new([block; 64]),
        }
    }

    #[test]
    fn the_detector_reports_a_second_different_statement_for_a_slot() {
        let mut d = Detector::default();
        assert_eq!(d.observe(&vote(0, 1, 5, 1), 10), None);
        assert_eq!(d.observe(&vote(0, 1, 5, 1), 10), None, "the same statement");
        let first = vote(0, 1, 5, 1);
        assert_eq!(
            d.observe(&vote(0, 1, 5, 2), 10),
            Some((first.what, first.signature))
        );
        // Other slots, signers and epochs are not conflicts.
        assert_eq!(d.observe(&vote(0, 1, 6, 2), 10), None);
        assert_eq!(d.observe(&vote(0, 2, 5, 2), 10), None);
        assert_eq!(d.observe(&vote(1, 1, 5, 2), 10), None);
        // A proposal and a vote for one round are different slots.
        let mut p = vote(0, 1, 5, 3);
        p.slot = Slot::Proposal(Round::new(5));
        assert_eq!(d.observe(&p, 10), None);
        // A forged first statement is replaced.
        d.replace(&vote(0, 1, 5, 2));
        assert!(d.observe(&vote(0, 1, 5, 2), 10).is_none());
    }

    #[test]
    fn each_signer_keeps_only_its_share_and_old_epochs_are_pruned() {
        let mut d = Detector::default();
        for view in 0..5 {
            d.observe(&vote(0, 1, view, 1), 3);
        }
        d.observe(&vote(0, 2, 0, 1), 3);
        assert_eq!(d.len(), 4, "signer 1 keeps 3, signer 2 its 1");
        assert!(
            d.observe(&vote(0, 1, 0, 2), 3).is_none(),
            "signer 1's oldest forgotten"
        );
        assert!(d.observe(&vote(0, 2, 0, 2), 3).is_some(), "signer 2's kept");
        d.observe(&vote(1, 2, 0, 1), 3);
        d.prune(EpochNumber::new(1));
        assert_eq!(d.len(), 1);
        assert!(d.observe(&vote(1, 2, 0, 2), 3).is_some());
    }

    #[test]
    fn the_pool_holds_one_per_offender_and_at_most_max() {
        let mut pool = Pool::default();
        assert!(pool.insert(id(1), vec![4, 1], true));
        assert!(!pool.insert(id(1), vec![4, 2], true), "one per offender");
        for n in 2..=u8::try_from(Pool::MAX).unwrap() {
            assert!(pool.insert(id(n), vec![4, n], n == 2));
        }
        assert!(!pool.insert(id(200), vec![4], true), "full");
        assert_eq!(pool.own().collect::<Vec<_>>(), vec![&[4u8, 1][..], &[4, 2]]);
        assert_eq!(pool.len(), Pool::MAX);
        let gone = pool.retain(|k, _| *k != id(1));
        assert_eq!(gone, vec![id(1)]);
        assert!(!pool.contains(&id(1)));
        assert_eq!(pool.entries().next().map(|(k, _)| *k), Some(id(2)));
    }
}
