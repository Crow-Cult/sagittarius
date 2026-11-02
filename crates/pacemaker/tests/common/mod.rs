//! Test driver: real keys from `sagittarius-testkit` and a virtual clock that
//! carries out the pacemaker's timer actions.

#![allow(dead_code, unreachable_pub)]

use std::collections::BTreeMap;

use sagittarius_crypto::Ed25519Verifier;
use sagittarius_pacemaker::{Action, Env, Pacemaker, PacemakerConfig, TimerKind};
use sagittarius_testkit::TestNetwork;
use sagittarius_types::{
    BlockId, CertVerifier, Digest, ParentCertificate, Round, TimerId, ValidatorId, VerifiedParent,
    VerifiedTc, VerifiedTimeout,
};

pub fn r(view: u64) -> Round {
    Round::new(view)
}

pub fn block(byte: u8) -> BlockId {
    BlockId::new(Digest::new([byte; 32]))
}

/// Verified evidence signed by `net`'s keys.
pub struct Evidence<'a> {
    pub net: &'a TestNetwork,
    pub certs: CertVerifier<'a, Ed25519Verifier>,
}

impl<'a> Evidence<'a> {
    pub fn new(net: &'a TestNetwork) -> Self {
        Self {
            net,
            certs: net.cert_verifier(),
        }
    }

    pub fn genesis(&self) -> VerifiedParent {
        self.certs
            .verify_certificate(&ParentCertificate::Genesis)
            .unwrap()
    }

    pub fn qc(&self, view: u64) -> VerifiedParent {
        let qc = self
            .net
            .full_qc(r(view), block(u8::try_from(view % 251).unwrap()));
        self.certs
            .verify_certificate(&ParentCertificate::Quorum(qc))
            .unwrap()
    }

    pub fn tc(&self, view: u64) -> VerifiedTc {
        self.certs.verify_tc(&self.net.full_tc(r(view))).unwrap()
    }

    pub fn timeout(&self, index: usize, view: u64) -> VerifiedTimeout {
        self.certs
            .verify_timeout(&self.net.timeout(index, r(view)))
            .unwrap()
    }
}

/// Round-robin over canonical indices: `leader(v)` is validator `v mod n`.
pub fn round_robin(net: &TestNetwork) -> impl Fn(Round) -> ValidatorId + '_ {
    move |view: Round| {
        let n = u64::try_from(net.len()).unwrap();
        net.id(usize::try_from(view.get() % n).unwrap())
    }
}

/// A pacemaker for canonical index `me` under a virtual clock.
pub struct Node<'a, L> {
    pub pm: Pacemaker,
    pub env_leaders: L,
    pub evidence: &'a Evidence<'a>,
    pub now: u64,
    seq: u64,
    queue: BTreeMap<(u64, u64), TimerId>,
    deadlines: BTreeMap<TimerId, (u64, u64)>,
    /// Every action with the virtual time it was emitted at.
    pub log: Vec<(u64, Action)>,
}

impl<'a, L: Fn(Round) -> ValidatorId> Node<'a, L> {
    pub fn new(evidence: &'a Evidence<'a>, me: usize, leaders: L) -> Self {
        let config =
            PacemakerConfig::new(*evidence.net.genesis().timing(), evidence.net.id(me)).unwrap();
        Self {
            pm: Pacemaker::new(config),
            env_leaders: leaders,
            evidence,
            now: 0,
            seq: 0,
            queue: BTreeMap::new(),
            deadlines: BTreeMap::new(),
            log: Vec::new(),
        }
    }

    pub fn start(&mut self) -> Vec<Action> {
        let genesis = self.evidence.genesis();
        self.with_env(|pm, env| pm.start(&genesis, env))
    }

    pub fn qc(&mut self, view: u64) -> Vec<Action> {
        let qc = self.evidence.qc(view);
        self.with_env(|pm, env| pm.on_qc(&qc, env))
    }

    pub fn tc(&mut self, view: u64) -> Vec<Action> {
        let tc = self.evidence.tc(view);
        self.with_env(|pm, env| pm.on_tc(&tc, env))
    }

    pub fn timeout(&mut self, index: usize, view: u64) -> Vec<Action> {
        let timeout = self.evidence.timeout(index, view);
        self.with_env(|pm, env| pm.on_timeout(&timeout, env))
    }

    pub fn fire(&mut self, id: TimerId) -> Vec<Action> {
        let out = self.pm.on_timer(id);
        self.record(out)
    }

    /// Moves virtual time forward by `ms`, firing due timers in deadline order.
    pub fn advance(&mut self, ms: u64) -> Vec<Action> {
        let until = self.now + ms;
        let mut all = Vec::new();
        while let Some((&(deadline, seq), &id)) = self.queue.first_key_value() {
            if deadline > until {
                break;
            }
            self.queue.remove(&(deadline, seq));
            self.deadlines.remove(&id);
            self.now = deadline;
            all.extend(self.fire(id));
        }
        self.now = until;
        all
    }

    /// The live timer of `kind`, if armed.
    pub fn timer(&self, kind: TimerKind) -> Option<TimerId> {
        self.pm.timers().find(|(_, k)| *k == kind).map(|(id, _)| id)
    }

    pub fn with_env(
        &mut self,
        f: impl FnOnce(&mut Pacemaker, &Env<'_, L, Ed25519Verifier>) -> Vec<Action>,
    ) -> Vec<Action> {
        let env = Env {
            leaders: &self.env_leaders,
            certs: &self.evidence.certs,
        };
        let out = f(&mut self.pm, &env);
        self.record(out)
    }

    fn record(&mut self, out: Vec<Action>) -> Vec<Action> {
        for action in &out {
            match action {
                Action::ArmTimer {
                    id, duration_ms, ..
                } => {
                    let key = (self.now + duration_ms, self.seq);
                    self.seq += 1;
                    assert!(self.deadlines.insert(*id, key).is_none(), "timer ID reused");
                    self.queue.insert(key, *id);
                }
                Action::CancelTimer(id) => {
                    let key = self.deadlines.remove(id).expect("cancel of a live timer");
                    self.queue.remove(&key);
                }
                _ => {}
            }
            self.log.push((self.now, action.clone()));
        }
        out
    }
}

pub fn proposals(actions: &[Action]) -> Vec<(Round, Option<Round>)> {
    actions
        .iter()
        .filter_map(|a| match a {
            Action::Propose { view, entry_tc } => {
                Some((*view, entry_tc.as_ref().map(VerifiedTc::view)))
            }
            _ => None,
        })
        .collect()
}

pub fn entered(actions: &[Action]) -> Vec<Round> {
    actions
        .iter()
        .filter_map(|a| match a {
            Action::EnteredView { view, .. } => Some(*view),
            _ => None,
        })
        .collect()
}

pub fn armed(actions: &[Action]) -> Vec<(TimerKind, u64)> {
    actions
        .iter()
        .filter_map(|a| match a {
            Action::ArmTimer {
                kind, duration_ms, ..
            } => Some((*kind, *duration_ms)),
            _ => None,
        })
        .collect()
}
