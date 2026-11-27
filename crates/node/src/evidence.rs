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

use sagittarius_types::{ClaimOrBlock, EpochNumber, SignatureBytes, Slot, TxId, ValidatorId};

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

/// A pooled entry's key: its kind (`ENTRY_EVIDENCE` or
/// `ENTRY_REGISTRATION`) and the validator it is about (the offender, or
/// the key registering).
pub type Subject = (u8, ValidatorId);

/// One pooled entry: its bytes (kind first), its ID, and whether it is
/// this node's own.
#[derive(Debug)]
struct Held {
    entry: Vec<u8>,
    id: TxId,
    own: bool,
}

/// D-221, D-222: the entries with no sender or nonce, evidence and
/// registrations, admitted by execution's own checks, one per subject; and
/// whether each is this node's own (detected here, or from a client),
/// which it re-sends until committed.
#[derive(Debug, Default)]
pub struct Pool {
    held: BTreeMap<Subject, Held>,
}

impl Pool {
    /// D-221: at most this many held.
    pub const MAX: usize = 64;

    pub fn contains(&self, subject: &Subject) -> bool {
        self.held.contains_key(subject)
    }

    /// Holds `entry` (ID `id`) for `subject`; false when one is already
    /// held or the pool is full.
    pub fn insert(&mut self, subject: Subject, entry: Vec<u8>, id: TxId, own: bool) -> bool {
        if self.held.len() >= Self::MAX || self.held.contains_key(&subject) {
            return false;
        }
        self.held.insert(subject, Held { entry, id, own });
        true
    }

    /// Every entry held, in subject order (evidence first).
    pub fn entries(&self) -> impl Iterator<Item = (&Subject, &[u8])> {
        self.held.iter().map(|(k, h)| (k, h.entry.as_slice()))
    }

    /// Whether an entry with ID `id` is held.
    pub fn holds(&self, id: &TxId) -> bool {
        self.held.values().any(|h| h.id == *id)
    }

    /// This node's own entries.
    pub fn own(&self) -> impl Iterator<Item = &[u8]> {
        self.held
            .values()
            .filter(|h| h.own)
            .map(|h| h.entry.as_slice())
    }

    /// Drops what `keep` refuses; returns each dropped subject and ID.
    pub fn retain(
        &mut self,
        mut keep: impl FnMut(&Subject, &[u8]) -> bool,
    ) -> Vec<(Subject, TxId)> {
        let gone: Vec<(Subject, TxId)> = self
            .held
            .iter()
            .filter(|(k, h)| !keep(k, &h.entry))
            .map(|(k, h)| (*k, h.id))
            .collect();
        for (k, _) in &gone {
            self.held.remove(k);
        }
        gone
    }

    /// How many of `kind` are held.
    pub fn count(&self, kind: u8) -> usize {
        self.held.keys().filter(|(k, _)| *k == kind).count()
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
    fn the_pool_holds_one_per_kind_and_subject_and_at_most_max() {
        let tx = |n: u8| TxId::new(Digest::new([n; 32]));
        let mut pool = Pool::default();
        assert!(pool.insert((4, id(1)), vec![4, 1], tx(1), true));
        assert!(
            !pool.insert((4, id(1)), vec![4, 2], tx(2), true),
            "one per offender"
        );
        assert!(
            pool.insert((5, id(1)), vec![5, 1], tx(3), false),
            "and per kind"
        );
        for n in 2..u8::try_from(Pool::MAX).unwrap() {
            assert!(pool.insert((4, id(n)), vec![4, n], tx(n + 100), n == 2));
        }
        assert!(!pool.insert((4, id(200)), vec![4], tx(200), true), "full");
        assert_eq!(pool.len(), Pool::MAX);
        assert_eq!((pool.count(4), pool.count(5)), (Pool::MAX - 1, 1));
        assert_eq!(pool.own().collect::<Vec<_>>(), vec![&[4u8, 1][..], &[4, 2]]);
        assert!(pool.holds(&tx(3)) && !pool.holds(&tx(2)));
        let gone = pool.retain(|k, _| *k != (4, id(1)));
        assert_eq!(gone, vec![((4, id(1)), tx(1))]);
        assert!(!pool.contains(&(4, id(1))) && pool.contains(&(5, id(1))));
        assert_eq!(pool.entries().next().map(|(k, _)| *k), Some((4, id(2))));
    }
}
