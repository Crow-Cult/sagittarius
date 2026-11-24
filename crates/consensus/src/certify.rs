//! State certificates (D-127): collecting validators' state votes into a
//! certificate, and checking a node's own roots against certificates. Each
//! certified height has one slot per commitment the chain certifies (one,
//! or two from protocol version 3, D-203): votes, certificates and own
//! claims are kept, and duplicate votes found, per height and commitment.
//!
//! Outside the reducer: blocks, votes and the safety rules never depend on
//! it. Pure and deterministic; the node runtime and the simulator feed it
//! verified votes and their own executed roots.

use std::collections::BTreeMap;

use sagittarius_types::{
    CertVerifier, Height, StateClaim, VerifiedStateCert, VerifiedStateVote, Verifier,
};

/// Votes are kept for heights at most this far above or below the node's
/// own executed height; others are dropped (a node that far behind catches
/// up by sync, not by certificates).
pub const VOTES_AHEAD: u64 = 1_000;
/// Formed certificates and own claims remembered for comparison, per
/// commitment.
pub const KEPT: usize = 256;
/// The most commitments a height has (D-203).
const COMMITMENTS: usize = 2;

/// A certified height and a commitment.
type Slot = (Height, u8);

fn slot(claim: &StateClaim) -> Slot {
    (claim.height, claim.commitment)
}

/// What adding a vote or an own claim found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Certified {
    /// Nothing new.
    Nothing,
    /// A quorum of stake signed this claim.
    Formed(VerifiedStateCert),
    /// This node's own root at a certified height differs from the
    /// certificate: its execution is not deterministic (D-127).
    Diverged {
        ours: StateClaim,
        certified: StateClaim,
    },
}

#[derive(Clone, Debug, Default)]
pub struct StateCertifier {
    /// Votes by height and commitment, then by validator index (the first
    /// vote counts).
    votes: BTreeMap<Slot, BTreeMap<usize, VerifiedStateVote>>,
    certified: BTreeMap<Slot, VerifiedStateCert>,
    /// This node's own claims, for comparison with certificates.
    ours: BTreeMap<Slot, StateClaim>,
    /// Votes from one validator for two claims at one height and
    /// commitment.
    pub conflicting: u64,
}

impl StateCertifier {
    pub fn new() -> Self {
        Self::default()
    }

    /// The certificate at `height` under `commitment`, if this node formed
    /// or stored one.
    pub fn certified(&self, height: Height, commitment: u8) -> Option<&VerifiedStateCert> {
        self.certified.get(&(height, commitment))
    }

    /// The highest height certified here under `commitment`.
    pub fn latest(&self, commitment: u8) -> Option<Height> {
        self.certified
            .keys()
            .rev()
            .find(|(_, c)| *c == commitment)
            .map(|(h, _)| *h)
    }

    /// Records this node's own claim (after executing a certified height)
    /// and compares it with a certificate already formed.
    pub fn own(&mut self, claim: StateClaim) -> Certified {
        self.ours.insert(slot(&claim), claim);
        trim(&mut self.ours);
        match self.certified.get(&slot(&claim)) {
            Some(cert) if *cert.claim() != claim => Certified::Diverged {
                ours: claim,
                certified: *cert.claim(),
            },
            _ => Certified::Nothing,
        }
    }

    /// Adds a verified vote. `applied` is this node's executed height.
    pub fn add<V: Verifier>(
        &mut self,
        certs: &CertVerifier<V>,
        vote: VerifiedStateVote,
        applied: Height,
    ) -> Certified {
        let at_slot = slot(vote.claim());
        let height = at_slot.0;
        if self.certified.contains_key(&at_slot)
            || height.get() > applied.get().saturating_add(VOTES_AHEAD)
        {
            return Certified::Nothing;
        }
        let at = self.votes.entry(at_slot).or_default();
        match at.get(&vote.index()) {
            Some(first) if first.claim() != vote.claim() => {
                self.conflicting += 1;
                return Certified::Nothing;
            }
            Some(_) => return Certified::Nothing,
            None => {
                at.insert(vote.index(), vote);
            }
        }
        let same: Vec<VerifiedStateVote> = at
            .values()
            .filter(|v| v.claim() == vote.claim())
            .copied()
            .collect();
        let Ok(cert) = certs.assemble_state_cert(&same) else {
            return Certified::Nothing;
        };
        self.votes.remove(&at_slot);
        // Heights far below what this node executed will not form here.
        let floor = Height::new(applied.get().saturating_sub(VOTES_AHEAD));
        self.votes = self.votes.split_off(&(floor, 0));
        self.certified.insert(at_slot, cert.clone());
        trim(&mut self.certified);
        match self.ours.get(&at_slot) {
            Some(ours) if ours != cert.claim() => Certified::Diverged {
                ours: *ours,
                certified: *cert.claim(),
            },
            _ => Certified::Formed(cert),
        }
    }

    /// Adopts a certificate verified elsewhere (a stored one at start-up,
    /// or one received with a checkpoint).
    pub fn adopt(&mut self, cert: VerifiedStateCert) {
        let at = slot(cert.claim());
        self.votes.remove(&at);
        self.certified.insert(at, cert);
        trim(&mut self.certified);
    }

    /// D-177: takes a certificate verified elsewhere (a follower's, from a
    /// committed range) as if it had formed here: compared with this
    /// node's own claim at its height, if any.
    pub fn received(&mut self, cert: VerifiedStateCert) -> Certified {
        let at = slot(cert.claim());
        if self.certified.contains_key(&at) {
            return Certified::Nothing;
        }
        self.votes.remove(&at);
        self.certified.insert(at, cert.clone());
        trim(&mut self.certified);
        match self.ours.get(&at) {
            Some(ours) if ours != cert.claim() => Certified::Diverged {
                ours: *ours,
                certified: *cert.claim(),
            },
            _ => Certified::Formed(cert),
        }
    }

    /// Heights and commitments with votes waiting for a quorum.
    pub fn open(&self) -> usize {
        self.votes.len()
    }
}

/// Keeps the newest [`KEPT`] entries per commitment, about: the newest
/// `KEPT` times the most commitments a height has.
fn trim<T>(map: &mut BTreeMap<Slot, T>) {
    while map.len() > KEPT * COMMITMENTS {
        map.pop_first();
    }
}
