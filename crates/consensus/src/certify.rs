//! State certificates (D-127): collecting validators' state votes into a
//! certificate, and checking a node's own roots against certificates.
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
/// Formed certificates and own claims remembered for comparison.
pub const KEPT: usize = 256;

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
    /// Votes by height, then by validator index (the first vote counts).
    votes: BTreeMap<Height, BTreeMap<usize, VerifiedStateVote>>,
    certified: BTreeMap<Height, VerifiedStateCert>,
    /// This node's own claims, for comparison with certificates.
    ours: BTreeMap<Height, StateClaim>,
    /// Votes from one validator for two claims at one height.
    pub conflicting: u64,
}

impl StateCertifier {
    pub fn new() -> Self {
        Self::default()
    }

    /// The certificate at `height`, if this node formed or stored one.
    pub fn certified(&self, height: Height) -> Option<&VerifiedStateCert> {
        self.certified.get(&height)
    }

    /// The highest certified height formed here.
    pub fn latest(&self) -> Option<Height> {
        self.certified.keys().next_back().copied()
    }

    /// Records this node's own claim (after executing a certified height)
    /// and compares it with a certificate already formed.
    pub fn own(&mut self, claim: StateClaim) -> Certified {
        self.ours.insert(claim.height, claim);
        trim(&mut self.ours);
        match self.certified.get(&claim.height) {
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
        let height = vote.claim().height;
        if self.certified.contains_key(&height)
            || height.get() > applied.get().saturating_add(VOTES_AHEAD)
        {
            return Certified::Nothing;
        }
        let at = self.votes.entry(height).or_default();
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
        self.votes.remove(&height);
        // Heights far below what this node executed will not form here.
        let floor = Height::new(applied.get().saturating_sub(VOTES_AHEAD));
        self.votes = self.votes.split_off(&floor);
        self.certified.insert(height, cert.clone());
        trim(&mut self.certified);
        match self.ours.get(&height) {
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
        let height = cert.claim().height;
        self.votes.remove(&height);
        self.certified.insert(height, cert);
        trim(&mut self.certified);
    }

    /// D-177: takes a certificate verified elsewhere (a follower's, from a
    /// committed range) as if it had formed here: compared with this
    /// node's own claim at its height, if any.
    pub fn received(&mut self, cert: VerifiedStateCert) -> Certified {
        let height = cert.claim().height;
        if self.certified.contains_key(&height) {
            return Certified::Nothing;
        }
        self.votes.remove(&height);
        self.certified.insert(height, cert.clone());
        trim(&mut self.certified);
        match self.ours.get(&height) {
            Some(ours) if ours != cert.claim() => Certified::Diverged {
                ours: *ours,
                certified: *cert.claim(),
            },
            _ => Certified::Formed(cert),
        }
    }

    /// Heights with votes waiting for a quorum.
    pub fn open(&self) -> usize {
        self.votes.len()
    }
}

/// Keeps the newest [`KEPT`] entries.
fn trim<T>(map: &mut BTreeMap<Height, T>) {
    while map.len() > KEPT {
        map.pop_first();
    }
}
