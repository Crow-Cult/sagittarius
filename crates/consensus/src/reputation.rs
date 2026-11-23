//! Leader reputation (D-102 to D-104).
//!
//! A view entered with `QC_{v-1}` and proposed without a timeout certificate
//! is *on track*: every node holding the certified block `B_{v-1}` agrees on
//! its chain, so the leader may depend on it. The leader is the D-13 leader
//! if that validator is *active*, and otherwise a replacement drawn by the
//! D-13 stake-weighted sample among the active validators, leaving out the
//! proposer of `B_{v-1}` unless no one else is active. A view entered by
//! timeout certificate keeps the D-13 leader: nodes may disagree on the
//! highest QC then, but not on the view number.
//!
//! A validator is active after a block at height `H` if it signed the
//! `justify` QC of one of the last [`WINDOW`] blocks of that block's chain
//! (those certify heights `H - WINDOW` to `H - 1`). The activity of a block
//! follows from its parent's and its own `justify`, so it is part of the
//! chain, not of any node's local view. Near genesis every validator counts
//! as active.

use sagittarius_pacemaker::LeaderSchedule;
use sagittarius_types::{Height, Round, ValidatedBlock, ValidatorId, ValidatorSet, VerifiedParent};

/// Blocks whose `justify` signers count as active.
pub const WINDOW: u64 = 10;

/// Per validator (by set index), the height of the newest block on a chain
/// whose certificate it signed, as carried by the chain's `justify` QCs; 0
/// for none. Entries past the end are 0.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Activity(Vec<u64>);

impl Activity {
    /// The activity of a block whose `justify` certifies its parent at
    /// `parent_height`.
    #[must_use]
    pub fn extend(&self, justify: &VerifiedParent, parent_height: Height) -> Self {
        let mut seen = self.0.clone();
        if let VerifiedParent::Quorum(qc) = justify {
            for index in qc.signers().iter() {
                if seen.len() <= index {
                    seen.resize(index + 1, 0);
                }
                seen[index] = seen[index].max(parent_height.get());
            }
        }
        Self(seen)
    }

    /// The activity after the last of `blocks`, a contiguous chain in height
    /// order. Signatures older than the first `WINDOW` blocks before the last
    /// one make no difference to [`Activity::active`] at or above it, so a
    /// restarted node rebuilds its root's activity from its last `WINDOW`
    /// finalized blocks.
    pub fn from_chain(blocks: &[ValidatedBlock]) -> Self {
        blocks.iter().fold(Self::default(), |activity, block| {
            let parent = Height::new(block.height().get().saturating_sub(1));
            activity.extend(block.justify(), parent)
        })
    }

    /// Height of the newest certificate validator `index` signed on the chain.
    pub fn seen(&self, index: usize) -> u64 {
        self.0.get(index).copied().unwrap_or(0)
    }

    /// Whether validator `index` is active after a block at `height`.
    pub fn active(&self, index: usize, height: Height) -> bool {
        self.seen(index).saturating_add(WINDOW) >= height.get()
    }

    /// [`Activity::active`] for every validator of a set of `len`.
    pub fn eligible(&self, len: usize, height: Height) -> Vec<bool> {
        (0..len).map(|i| self.active(i, height)).collect()
    }

    /// Validators that are active after a block at `height` but would not be
    /// after its child unless the child's `justify` carries their vote: the
    /// ones a leader waits for (D-103).
    pub fn at_risk(&self, len: usize, height: Height) -> Vec<usize> {
        let next = Height::new(height.get().saturating_add(1));
        (0..len)
            .filter(|&i| self.active(i, height) && !self.active(i, next))
            .collect()
    }
}

/// What the on-track leader of the view after a block depends on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChainMeta {
    pub height: Height,
    /// `None` for genesis.
    pub proposer: Option<ValidatorId>,
    pub activity: Activity,
}

/// Who may propose a view, as a proposal's validity sees it.
pub trait ProposerRule {
    /// The D-13 leader: for a proposal that carries `TC_{v-1}`.
    fn d13(&self, view: Round) -> ValidatorId;

    /// The on-track leader of `view`, whose parent block has `parent`.
    fn on_track(&self, view: Round, parent: &ChainMeta) -> ValidatorId;

    /// The backup proposer of a view entered by timeout certificate: may
    /// also propose with `TC_{v-1}` (D-102).
    fn backup(&self, view: Round) -> ValidatorId;
}

/// D-104 over a [`LeaderSchedule`] and the epoch's validator set.
pub struct Reputation<'a, L> {
    pub schedule: &'a L,
    pub set: &'a ValidatorSet,
}

impl<L: LeaderSchedule> ProposerRule for Reputation<'_, L> {
    fn d13(&self, view: Round) -> ValidatorId {
        self.schedule.leader(view)
    }

    fn on_track(&self, view: Round, parent: &ChainMeta) -> ValidatorId {
        on_track_leader(self.schedule, self.set, view, parent)
    }

    fn backup(&self, view: Round) -> ValidatorId {
        backup_leader(self.schedule, self.set, view)
    }
}

/// D-102: the D-13 sample for `view` among everyone but its D-13 leader
/// (the D-13 leader itself in a set of one).
pub fn backup_leader<L: LeaderSchedule + ?Sized>(
    schedule: &L,
    set: &ValidatorSet,
    view: Round,
) -> ValidatorId {
    let d13 = schedule.leader(view);
    let mut others = vec![true; set.len()];
    if let Some(i) = set.index_of(&d13) {
        others[i] = false;
    }
    schedule.leader_among(view, &others).unwrap_or(d13)
}

/// D-104: the D-13 leader of `view` if it is active after `parent`;
/// otherwise the D-13 sample among the active validators other than
/// `parent`'s proposer (or among all active ones if that leaves none).
pub fn on_track_leader<L: LeaderSchedule + ?Sized>(
    schedule: &L,
    set: &ValidatorSet,
    view: Round,
    parent: &ChainMeta,
) -> ValidatorId {
    let d13 = schedule.leader(view);
    let eligible = parent.activity.eligible(set.len(), parent.height);
    if set.index_of(&d13).is_some_and(|i| eligible[i]) {
        return d13;
    }
    let mut candidates = eligible.clone();
    if let Some(i) = parent.proposer.and_then(|p| set.index_of(&p)) {
        candidates[i] = false;
    }
    if !candidates.contains(&true) {
        candidates = eligible;
    }
    schedule.leader_among(view, &candidates).unwrap_or(d13)
}

/// A rule with one leader for every view, for tests of the tree alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FixedLeader(pub ValidatorId);

impl ProposerRule for FixedLeader {
    fn d13(&self, _view: Round) -> ValidatorId {
        self.0
    }

    fn on_track(&self, _view: Round, _parent: &ChainMeta) -> ValidatorId {
        self.0
    }

    fn backup(&self, _view: Round) -> ValidatorId {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sagittarius_testkit::TestNetwork;

    /// The genesis D-13 schedule, as the runtime supplies it.
    struct Schedule<'a>(&'a TestNetwork);

    impl LeaderSchedule for Schedule<'_> {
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

    /// D-104, branch by branch (verification review, 2026-11-10), after a
    /// block at height 30 (active: signed a certificate at height 20 or
    /// above).
    #[test]
    fn on_track_leaders_follow_the_d104_rule_in_every_branch() {
        let net = TestNetwork::new(&[1, 2, 3, 4]);
        let schedule = Schedule(&net);
        let set = net.set();
        let index = |id: ValidatorId| set.index_of(&id).unwrap();
        let meta = |proposer: usize, seen: Vec<u64>| ChainMeta {
            height: Height::new(30),
            proposer: Some(net.id(proposer)),
            activity: Activity(seen),
        };
        let (mut kept, mut moved, mut fallback) = (0, 0, 0);
        for v in 1..300 {
            let view = Round::new(v);
            let d13 = index(schedule.leader(view));
            let parent = (d13 + 1 + usize::try_from(v).unwrap() % 3) % 4;
            assert_ne!(parent, d13);

            // An active D-13 leader keeps its view, even as the parent's proposer.
            for proposer in [parent, d13] {
                let leader = on_track_leader(&schedule, set, view, &meta(proposer, vec![25; 4]));
                assert_eq!(index(leader), d13);
                kept += 1;
            }

            // An inactive one hands it to the D-13 sample among the active
            // validators other than the parent's proposer.
            let mut seen = vec![25; 4];
            seen[d13] = 0;
            let leader = index(on_track_leader(
                &schedule,
                set,
                view,
                &meta(parent, seen.clone()),
            ));
            let mut candidates = vec![true; 4];
            candidates[d13] = false;
            candidates[parent] = false;
            assert_eq!(
                Some(net.id(leader)),
                schedule.leader_among(view, &candidates)
            );
            assert!(leader != d13 && leader != parent);
            moved += 1;

            // If the parent's proposer is the only active validator, it leads.
            let mut alone = vec![0; 4];
            alone[parent] = 25;
            let leader = on_track_leader(&schedule, set, view, &meta(parent, alone));
            assert_eq!(index(leader), parent);
            fallback += 1;

            // With no one active (unreachable after a valid QC), the D-13 leader.
            let leader = on_track_leader(&schedule, set, view, &meta(parent, vec![0; 4]));
            assert_eq!(index(leader), d13);
        }
        assert!(kept > 0 && moved > 0 && fallback > 0);
    }

    #[test]
    fn a_backup_is_never_the_d13_leader_unless_it_is_alone() {
        let net = TestNetwork::new(&[1, 2, 3, 4]);
        let schedule = Schedule(&net);
        for v in 1..300 {
            let view = Round::new(v);
            assert_ne!(
                backup_leader(&schedule, net.set(), view),
                schedule.leader(view)
            );
        }
        let solo = TestNetwork::new(&[5]);
        let schedule = Schedule(&solo);
        assert_eq!(
            backup_leader(&schedule, solo.set(), Round::new(3)),
            solo.id(0)
        );
    }

    #[test]
    fn activity_records_each_certificate_signer_at_its_height_and_never_falls() {
        let net = TestNetwork::new(&[1, 1, 1, 1]);
        let certs = net.cert_verifier();
        let chain = net.chain(4);
        let qc = |height: usize, signers: &[usize]| {
            VerifiedParent::Quorum(
                certs
                    .verify_qc(&net.qc(
                        chain[height - 1].round(),
                        chain[height - 1].id(),
                        signers.iter().copied(),
                    ))
                    .unwrap(),
            )
        };
        let a = Activity::default().extend(&qc(3, &[0, 1, 2]), Height::new(3));
        assert_eq!(
            (0..4).map(|i| a.seen(i)).collect::<Vec<_>>(),
            vec![3, 3, 3, 0]
        );
        // An older certificate does not lower what a newer one recorded.
        let b = a.extend(&qc(2, &[0, 1, 3]), Height::new(2));
        assert_eq!(
            (0..4).map(|i| b.seen(i)).collect::<Vec<_>>(),
            vec![3, 3, 3, 2]
        );
        // The genesis certificate records no one.
        assert_eq!(
            Activity::default().extend(
                &VerifiedParent::Genesis {
                    genesis_id: net.genesis().genesis_id()
                },
                Height::ZERO
            ),
            Activity::default()
        );
        // Over a chain of full certificates, everyone signed the last justify.
        let rebuilt = Activity::from_chain(&chain);
        assert!((0..4).all(|i| rebuilt.seen(i) == 3));
    }

    #[test]
    fn activity_window_and_risk() {
        let mut a = Activity::default();
        // Near genesis everyone is active.
        assert!(a.active(3, Height::new(WINDOW)));
        assert!(!a.active(3, Height::new(WINDOW + 1)));
        a.0 = vec![5, 20, 0];
        assert!(a.active(0, Height::new(15)));
        assert!(!a.active(0, Height::new(16)));
        assert_eq!(a.at_risk(3, Height::new(15)), vec![0]);
        assert!(a.active(1, Height::new(30)));
        assert_eq!(
            a.eligible(4, Height::new(30)),
            vec![false, true, false, false]
        );
    }
}
