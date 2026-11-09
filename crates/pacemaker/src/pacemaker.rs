//! The pacemaker state machine: transitions E1, P1, P1a, P1b, O1, O2, and T2
//! of the transition table in `docs/protocol.md`.

use std::collections::{BTreeMap, BTreeSet};

use sagittarius_types::{
    CertVerifier, Round, TimerId, Timing, TimingError, ValidatorId, VerifiedParent, VerifiedTc,
    VerifiedTimeout, Verifier,
};

use crate::collector::{Insert, TimeoutCollector};
use crate::timer::ViewTiming;

/// `leader(epoch, view)` for the pacemaker's epoch (decision D-13), and
/// the reputation schedule's sampling over a subset (D-102 to D-104).
///
/// The stake-weighted schedule lives in `sagittarius-crypto`, which the
/// pacemaker must not depend on; the runtime supplies it through this trait.
/// Both methods must be pure functions of their arguments.
pub trait LeaderSchedule {
    /// The D-13 leader of `view`.
    fn leader(&self, view: Round) -> ValidatorId;

    /// The D-13 stake-weighted sample for `view` restricted to the
    /// validators whose set index is `true` in `eligible`; `None` if none is.
    fn leader_among(&self, view: Round, eligible: &[bool]) -> Option<ValidatorId>;

    /// The leader of `view` as entered with `entry` (D-102): consensus
    /// supplies the on-track leader for `Entry::Qc`; `None` when it cannot
    /// tell yet (the certified block is not known). The default is D-13.
    fn leader_for(&self, view: Round, entry: Entry) -> Option<ValidatorId> {
        let _ = entry;
        Some(self.leader(view))
    }

    /// D-102: the backup proposer of a view entered by timeout certificate,
    /// which proposes only if the D-13 leader has not 2Δ after its own wait.
    /// The default has none.
    fn backup(&self, view: Round) -> Option<ValidatorId> {
        let _ = view;
        None
    }
}

/// A plain function of the view: D-13 only, without reputation (tests).
impl<F: Fn(Round) -> ValidatorId> LeaderSchedule for F {
    fn leader(&self, view: Round) -> ValidatorId {
        self(view)
    }

    fn leader_among(&self, view: Round, _eligible: &[bool]) -> Option<ValidatorId> {
        Some(self(view))
    }
}

/// Read-only collaborators for one transition.
pub struct Env<'a, L, V> {
    pub leaders: &'a L,
    /// The epoch's certificate verifier; its context and validator set decide
    /// which evidence is accepted and how much power a timeout carries.
    pub certs: &'a CertVerifier<'a, V>,
}

/// Fixed per-node settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PacemakerConfig {
    timing: ViewTiming,
    self_id: ValidatorId,
}

impl PacemakerConfig {
    /// `timing` is the genesis timing; it is checked again here so that an
    /// unchecked value cannot reach the timer arithmetic.
    pub fn new(timing: Timing, self_id: ValidatorId) -> Result<Self, TimingError> {
        Ok(Self {
            timing: ViewTiming::new(timing)?,
            self_id,
        })
    }

    pub fn timing(&self) -> &ViewTiming {
        &self.timing
    }

    pub fn self_id(&self) -> ValidatorId {
        self.self_id
    }
}

/// The evidence a view was entered with: a certificate from the previous view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Entry {
    /// `QC_{v-1}` (or the genesis certificate, for view 1).
    Qc,
    /// `TC_{v-1}`.
    Tc,
}

/// What an armed timer is for. Every live timer belongs to the current view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TimerKind {
    /// `ViewTimer(v)`; on expiry the node times out (O1).
    View(Round),
    /// One rung of the leader-wait ladder: fires `after_ms` after view entry
    /// (P1, P1a, P1b; see [`ViewTiming::leader_wait_ladder`]).
    LeaderWait { view: Round, after_ms: u64 },
    /// Resend the node's own timeout for the view (O1).
    Retransmit(Round),
    /// D-102: as the backup proposer of a view entered by TC, propose if the
    /// D-13 leader has not.
    Backup(Round),
}

/// Why the pacemaker stopped. A stopped pacemaker ignores every input.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StopReason {
    /// H1: conflicting certificates or a conflicting commit; set by consensus.
    Halted,
    /// All `u64` timer IDs were used. Reusing one would let a stale expiry
    /// pass as a live one, so the node stops making progress instead.
    TimerIdsExhausted,
}

/// Requests from the pacemaker, in the order they must be carried out.
///
/// Timer actions go to the runtime scheduler. The others go to the consensus
/// reducer, which owns certificates, blocks, and the safety rules: every
/// signature passes through the durable intent path there, never here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Deliver `TimerExpired(id)` after `duration_ms` of runtime time.
    ArmTimer {
        id: TimerId,
        kind: TimerKind,
        duration_ms: u64,
    },
    /// The timer will not be needed; an expiry that still arrives is ignored.
    CancelTimer(TimerId),
    /// E1: `view` is now current. Consensus drops vote collectors below it and
    /// votes only in this view.
    EnteredView { view: Round, entry: Entry },
    /// E1 after `TC_{v-1}`: send `NewView(view, high_qc)` to `leader`.
    SendNewView { view: Round, leader: ValidatorId },
    /// P2: build a block on `high_qc` for `view` and propose it, attaching
    /// `entry_tc` (`TC_{view-1}`) exactly when it is `Some`. Emitted at most
    /// once per view; consensus still applies the P2 safety guard.
    Propose {
        view: Round,
        entry_tc: Option<VerifiedTc>,
    },
    /// D-102: as the backup proposer of `view` (entered by `TC_{view-1}`),
    /// propose unless a valid proposal for `view` was already seen.
    ProposeAsBackup { view: Round },
    /// O1 or O2: authorize, persist, sign, and broadcast `Timeout(view)`. Once
    /// signed, consensus feeds the verified timeout back through
    /// [`Pacemaker::on_timeout`] so that it counts toward `TC_view`.
    SendTimeout { view: Round },
    /// Rebroadcast the already-signed `Timeout(view)`; no new signature.
    RetransmitTimeout { view: Round },
    /// T2: forward the certificate to every validator.
    BroadcastTc(VerifiedTc),
    /// The pacemaker stopped and will ignore further inputs.
    Stopped(StopReason),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct LeaderWait {
    /// Largest ladder rung that has fired: a lower bound on the time since
    /// view entry, the only notion of elapsed time the pacemaker has.
    elapsed_ms: u64,
}

/// Logical pacemaker for one validator in one epoch.
///
/// Pure and deterministic: the same configuration and the same ordered calls
/// give the same actions. It reads no clock; time arrives as expiries of the
/// timers it asked for, each with a fresh [`TimerId`], so an expiry for a
/// cancelled or already-fired timer is recognized and ignored.
///
/// Evidence enters only as `Verified*` values, which only `CertVerifier`
/// constructs, and must match the [`Env`]'s context and epoch. The pacemaker
/// tracks the view of `high_qc`; the certificate itself, the lock, and vote
/// authorization belong to consensus and the safety rules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pacemaker {
    config: PacemakerConfig,
    current_view: Round,
    high_qc_view: Round,
    /// `TC_{v-1}` when the current view was entered by timeout certificate.
    entry_tc: Option<VerifiedTc>,
    /// `d_k` of the current view; also the retransmission interval.
    view_timer_ms: u64,
    leader_wait: Option<LeaderWait>,
    proposed: bool,
    /// Views at or above the current one for which `SendTimeout` was emitted.
    own_timeouts: BTreeSet<Round>,
    collector: TimeoutCollector,
    timers: BTreeMap<TimerId, TimerKind>,
    /// Next unused timer ID; `None` once all are used.
    next_timer: Option<TimerId>,
    stopped: Option<StopReason>,
}

impl Pacemaker {
    /// A pacemaker in view 0 with nothing armed. Call [`Pacemaker::start`].
    pub fn new(config: PacemakerConfig) -> Self {
        Self::with_first_timer_id(config, TimerId::ZERO)
    }

    fn with_first_timer_id(config: PacemakerConfig, first: TimerId) -> Self {
        Self {
            config,
            current_view: Round::ZERO,
            high_qc_view: Round::ZERO,
            entry_tc: None,
            view_timer_ms: config.timing.timer_ms(0),
            leader_wait: None,
            proposed: false,
            own_timeouts: BTreeSet::new(),
            collector: TimeoutCollector::default(),
            timers: BTreeMap::new(),
            next_timer: Some(first),
            stopped: None,
        }
    }

    pub fn config(&self) -> &PacemakerConfig {
        &self.config
    }

    pub fn current_view(&self) -> Round {
        self.current_view
    }

    pub fn high_qc_view(&self) -> Round {
        self.high_qc_view
    }

    /// The certificate the current view was entered with, if it was a TC.
    pub fn entry_tc(&self) -> Option<&VerifiedTc> {
        self.entry_tc.as_ref()
    }

    /// `d_k` armed for the current view.
    pub fn view_timer_ms(&self) -> u64 {
        self.view_timer_ms
    }

    pub fn stopped(&self) -> Option<StopReason> {
        self.stopped
    }

    /// Live timers in ID order.
    pub fn timers(&self) -> impl Iterator<Item = (TimerId, TimerKind)> + '_ {
        self.timers.iter().map(|(&id, &kind)| (id, kind))
    }

    /// Timeouts buffered toward certificates, across all views.
    pub fn buffered_timeouts(&self) -> usize {
        self.collector.len()
    }

    /// Enters the view after the node's `high_qc`: view 1 from the genesis
    /// certificate at first boot, or the view after the recovered `high_qc`
    /// on restart. A view is never entered without evidence, so no persisted
    /// view number is trusted here.
    pub fn start<L: LeaderSchedule, V: Verifier>(
        &mut self,
        high_qc: &VerifiedParent,
        env: &Env<'_, L, V>,
    ) -> Vec<Action> {
        self.on_qc(high_qc, env)
    }

    /// T1 (pacemaker part): a valid certificate was observed, from a proposal's
    /// `justify`, a formed QC, a `NewView` (N1), or sync.
    ///
    /// Raises `high_qc_view`; enters view `w + 1` if that is above the current
    /// view (E1); otherwise lets a waiting leader re-evaluate its deadline (P1a).
    pub fn on_qc<L: LeaderSchedule, V: Verifier>(
        &mut self,
        qc: &VerifiedParent,
        env: &Env<'_, L, V>,
    ) -> Vec<Action> {
        let mut out = Vec::new();
        if self.stopped.is_some() {
            return out;
        }
        if let VerifiedParent::Quorum(qc) = qc
            && (qc.context() != env.certs.context() || qc.epoch() != env.certs.set().epoch())
        {
            return out;
        }
        let w = qc.view();
        let raised = w > self.high_qc_view;
        if raised {
            self.high_qc_view = w;
        }
        match w.checked_next() {
            Some(next) if next > self.current_view => {
                self.enter(next, None, env, &mut out);
            }
            _ if raised => self.reevaluate_wait(&mut out),
            _ => {}
        }
        out
    }

    /// T2: a valid timeout certificate was received (alone or as a proposal's
    /// entry evidence). Forwards it and enters view `w + 1`, once.
    pub fn on_tc<L: LeaderSchedule, V: Verifier>(
        &mut self,
        tc: &VerifiedTc,
        env: &Env<'_, L, V>,
    ) -> Vec<Action> {
        let mut out = Vec::new();
        if self.stopped.is_some()
            || tc.context() != env.certs.context()
            || tc.epoch() != env.certs.set().epoch()
        {
            return out;
        }
        self.enter_by_tc(tc.clone(), env, &mut out);
        out
    }

    /// O2: a verified timeout, from another validator or the node's own,
    /// looped back after signing.
    ///
    /// At weak-quorum power the node joins with its own timeout for that view;
    /// at quorum power it forms `TC_w` and runs T2.
    pub fn on_timeout<L: LeaderSchedule, V: Verifier>(
        &mut self,
        timeout: &VerifiedTimeout,
        env: &Env<'_, L, V>,
    ) -> Vec<Action> {
        let mut out = Vec::new();
        if self.stopped.is_some()
            || timeout.context() != env.certs.context()
            || timeout.epoch() != env.certs.set().epoch()
        {
            return out;
        }
        let set = env.certs.set();
        let w = timeout.view();
        let Insert::Added { power } = self.collector.insert(*timeout, self.current_view, set)
        else {
            return out;
        };
        if power >= set.weak_quorum() && !self.own_timeouts.contains(&w) {
            self.send_own_timeout(w, &mut out);
        }
        if power >= set.quorum()
            && let Ok(tc) = env.certs.assemble_tc(&self.collector.timeouts(w))
        {
            self.enter_by_tc(tc, env, &mut out);
        }
        out
    }

    /// A timer requested by an [`Action::ArmTimer`] expired.
    ///
    /// Expiries for cancelled, already-fired, or unknown IDs are ignored.
    pub fn on_timer(&mut self, id: TimerId) -> Vec<Action> {
        let mut out = Vec::new();
        if self.stopped.is_some() {
            return out;
        }
        let Some(kind) = self.timers.remove(&id) else {
            return out;
        };
        match kind {
            // O1
            TimerKind::View(view) if view == self.current_view => {
                if !self.own_timeouts.contains(&view) {
                    self.send_own_timeout(view, &mut out);
                }
            }
            // P1b, through the ladder
            TimerKind::LeaderWait { view, after_ms } if view == self.current_view => {
                if let Some(wait) = &mut self.leader_wait {
                    wait.elapsed_ms = wait.elapsed_ms.max(after_ms);
                }
                self.reevaluate_wait(&mut out);
            }
            TimerKind::Backup(view) if view == self.current_view && !self.proposed => {
                self.proposed = true;
                out.push(Action::ProposeAsBackup { view });
            }
            TimerKind::Retransmit(view) if view == self.current_view => {
                out.push(Action::RetransmitTimeout { view });
                self.arm(TimerKind::Retransmit(view), self.view_timer_ms, &mut out);
            }
            _ => {}
        }
        out
    }

    /// H1: stop proposing and timing out. Cancels every timer; later inputs
    /// are ignored. Leaving this state requires operator action (D-23).
    pub fn halt(&mut self) -> Vec<Action> {
        let mut out = Vec::new();
        if self.stopped.is_none() {
            self.stop(StopReason::Halted, &mut out);
        }
        out
    }

    fn enter_by_tc<L: LeaderSchedule, V: Verifier>(
        &mut self,
        tc: VerifiedTc,
        env: &Env<'_, L, V>,
        out: &mut Vec<Action>,
    ) {
        match tc.view().checked_next() {
            Some(next) if next > self.current_view => {
                out.push(Action::BroadcastTc(tc.clone()));
                self.enter(next, Some(tc), env, out);
            }
            _ => {}
        }
    }

    /// E1, then P1 if the node leads the new view.
    fn enter<L: LeaderSchedule, V: Verifier>(
        &mut self,
        view: Round,
        entry_tc: Option<VerifiedTc>,
        env: &Env<'_, L, V>,
        out: &mut Vec<Action>,
    ) {
        debug_assert!(view > self.current_view);
        for id in std::mem::take(&mut self.timers).into_keys() {
            out.push(Action::CancelTimer(id));
        }
        let entry = if entry_tc.is_some() {
            Entry::Tc
        } else {
            Entry::Qc
        };
        self.current_view = view;
        self.entry_tc = entry_tc;
        self.leader_wait = None;
        self.proposed = false;
        self.collector.advance(view);
        self.own_timeouts = self.own_timeouts.split_off(&view);
        out.push(Action::EnteredView { view, entry });

        let k = ViewTiming::backoff_exponent(view, self.high_qc_view);
        self.view_timer_ms = self.config.timing.timer_ms(k);
        self.arm(TimerKind::View(view), self.view_timer_ms, out);
        if self.own_timeouts.contains(&view) {
            // Joined this view's timeout (O2) before entering it.
            self.arm(TimerKind::Retransmit(view), self.view_timer_ms, out);
        }

        // D-102: after a timeout certificate the D-13 leader leads; after
        // `QC_{v-1}` the on-track leader, which consensus may not know yet.
        let is_leader = env.leaders.leader_for(view, entry) == Some(self.config.self_id);
        if entry == Entry::Tc && !is_leader {
            let leader = env.leaders.leader(view);
            out.push(Action::SendNewView { view, leader });
        }
        if is_leader {
            self.start_leading(out);
        } else if entry == Entry::Tc && env.leaders.backup(view) == Some(self.config.self_id) {
            let k = ViewTiming::backoff_exponent(view, self.high_qc_view);
            let delta = self.config.timing.timing().delta_ms;
            let after = self
                .config
                .timing
                .leader_wait_ms(k)
                .saturating_add(delta.saturating_mul(2));
            self.arm(TimerKind::Backup(view), after, out);
        }
    }

    /// D-102: consensus learned that this node is the on-track leader of the
    /// current view only after entering it (the certified block arrived
    /// late). Starts leading if the view was entered by QC and nothing was
    /// proposed or waited for yet.
    pub fn lead_on_track(&mut self, view: Round) -> Vec<Action> {
        let mut out = Vec::new();
        if self.stopped.is_none()
            && view == self.current_view
            && self.entry_tc.is_none()
            && !self.proposed
            && self.leader_wait.is_none()
        {
            self.start_leading(&mut out);
        }
        out
    }

    /// Whether this node proposed in the current view.
    pub fn proposed(&self) -> bool {
        self.proposed
    }

    /// P1: propose at once on `QC_{v-1}`, otherwise start the leader wait.
    fn start_leading(&mut self, out: &mut Vec<Action>) {
        if self.stopped.is_some() {
            return;
        }
        if self.has_previous_view_qc() {
            self.propose(out);
            return;
        }
        let k = ViewTiming::backoff_exponent(self.current_view, self.high_qc_view);
        self.leader_wait = Some(LeaderWait { elapsed_ms: 0 });
        let view = self.current_view;
        for after_ms in self.config.timing.leader_wait_ladder(k) {
            self.arm(TimerKind::LeaderWait { view, after_ms }, after_ms, out);
        }
    }

    /// P1a and P1b: propose if `QC_{v-1}` is known or the current deadline
    /// `wait(high_qc)` has passed; otherwise drop ladder rungs above it.
    fn reevaluate_wait(&mut self, out: &mut Vec<Action>) {
        let Some(wait) = &self.leader_wait else {
            return;
        };
        if self.proposed {
            return;
        }
        let k = ViewTiming::backoff_exponent(self.current_view, self.high_qc_view);
        let deadline = self.config.timing.leader_wait_ms(k);
        if self.has_previous_view_qc() || wait.elapsed_ms >= deadline {
            self.propose(out);
            return;
        }
        let late: Vec<TimerId> = self
            .timers
            .iter()
            .filter(|(_, kind)| matches!(kind, TimerKind::LeaderWait { after_ms, .. } if *after_ms > deadline))
            .map(|(&id, _)| id)
            .collect();
        for id in late {
            self.timers.remove(&id);
            out.push(Action::CancelTimer(id));
        }
    }

    fn has_previous_view_qc(&self) -> bool {
        self.high_qc_view.checked_next() == Some(self.current_view)
    }

    /// P2 request. `entry_tc` is attached exactly when `high_qc` is not from
    /// the previous view; the node then entered by `TC_{v-1}`, because entry
    /// by `QC_{v-1}` sets `high_qc_view` to `v - 1`.
    fn propose(&mut self, out: &mut Vec<Action>) {
        let entry_tc = if self.has_previous_view_qc() {
            None
        } else if let Some(tc) = &self.entry_tc {
            Some(tc.clone())
        } else {
            // Only reachable after a QC at view u64::MAX, which cannot be
            // followed by any view: no valid proposal exists, so stay silent.
            return;
        };
        self.proposed = true;
        self.leader_wait = None;
        let rungs: Vec<TimerId> = self
            .timers
            .iter()
            .filter(|(_, kind)| matches!(kind, TimerKind::LeaderWait { .. }))
            .map(|(&id, _)| id)
            .collect();
        for id in rungs {
            self.timers.remove(&id);
            out.push(Action::CancelTimer(id));
        }
        out.push(Action::Propose {
            view: self.current_view,
            entry_tc,
        });
    }

    /// O1 / O2: request the node's own timeout for `view` (at most once per
    /// view); start retransmitting if `view` is current.
    fn send_own_timeout(&mut self, view: Round, out: &mut Vec<Action>) {
        if self.stopped.is_some() || !self.own_timeouts.insert(view) {
            return;
        }
        out.push(Action::SendTimeout { view });
        if view == self.current_view
            && !self
                .timers
                .values()
                .any(|kind| *kind == TimerKind::Retransmit(view))
        {
            self.arm(TimerKind::Retransmit(view), self.view_timer_ms, out);
        }
    }

    fn arm(&mut self, kind: TimerKind, duration_ms: u64, out: &mut Vec<Action>) {
        if self.stopped.is_some() {
            return;
        }
        let Some(id) = self.next_timer else {
            self.stop(StopReason::TimerIdsExhausted, out);
            return;
        };
        self.next_timer = id.checked_next();
        self.timers.insert(id, kind);
        out.push(Action::ArmTimer {
            id,
            kind,
            duration_ms,
        });
    }

    fn stop(&mut self, reason: StopReason, out: &mut Vec<Action>) {
        for id in std::mem::take(&mut self.timers).into_keys() {
            out.push(Action::CancelTimer(id));
        }
        self.leader_wait = None;
        self.stopped = Some(reason);
        out.push(Action::Stopped(reason));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sagittarius_types::{Digest, Timing};

    #[test]
    fn exhausted_timer_ids_stop_the_pacemaker_instead_of_wrapping() {
        let config =
            PacemakerConfig::new(Timing::DEFAULT, ValidatorId::new(Digest::new([1; 32]))).unwrap();
        let mut pm = Pacemaker::with_first_timer_id(config, TimerId::new(u64::MAX));
        let mut out = Vec::new();
        pm.arm(TimerKind::View(Round::new(1)), 1000, &mut out);
        assert_eq!(pm.next_timer, None);
        pm.arm(TimerKind::Retransmit(Round::new(1)), 1000, &mut out);
        assert_eq!(
            out,
            vec![
                Action::ArmTimer {
                    id: TimerId::new(u64::MAX),
                    kind: TimerKind::View(Round::new(1)),
                    duration_ms: 1000
                },
                Action::CancelTimer(TimerId::new(u64::MAX)),
                Action::Stopped(StopReason::TimerIdsExhausted),
            ]
        );
        assert_eq!(pm.stopped(), Some(StopReason::TimerIdsExhausted));
        assert_eq!(pm.timers().count(), 0);
    }
}
