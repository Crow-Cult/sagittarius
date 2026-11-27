//! Fault injection (E9.5, D-223). Only with the `faults` feature, which is
//! off by default and never in a release: a validator can be told to break
//! the rules on purpose, so a devnet can show the honest nodes catching it
//! end to end (`scripts/devnet.py --equivocate`).
//!
//! `run --fault double-vote=VIEW`: the first vote the node sends at a view
//! of at least `VIEW`, in any epoch, is followed by a second vote for
//! another block in the same epoch and view, signed past the safety journal
//! (D-04). Both are sent to every peer, so every honest node receives the
//! pair and the detector (D-221) can catch it.

use std::str::FromStr;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use sagittarius_types::Round;

/// The misbehaviour asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// Double-vote once, at the first vote at or after this view.
    DoubleVote(u64),
}

impl FromStr for Fault {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.split_once('=') {
            Some(("double-vote", view)) => view
                .parse()
                .map(Self::DoubleVote)
                .map_err(|_| format!("bad view in {s:?}")),
            _ => Err(format!("unknown fault {s:?} (known: double-vote=VIEW)")),
        }
    }
}

/// An armed fault and whether it has fired.
#[derive(Debug)]
pub struct Armed {
    fault: OnceLock<Fault>,
    fired: AtomicBool,
}

impl Armed {
    pub const fn new() -> Self {
        Self {
            fault: OnceLock::new(),
            fired: AtomicBool::new(false),
        }
    }

    /// Arms `fault`; false if one was already armed.
    pub fn arm(&self, fault: Fault) -> bool {
        self.fault.set(fault).is_ok()
    }

    /// Whether to double this vote: true once, for the first vote at or
    /// after the armed view.
    pub fn double_vote(&self, view: Round) -> bool {
        match self.fault.get() {
            Some(Fault::DoubleVote(from)) if view.get() >= *from => {
                !self.fired.swap(true, Ordering::SeqCst)
            }
            _ => false,
        }
    }
}

impl Default for Armed {
    fn default() -> Self {
        Self::new()
    }
}

/// This process's fault, armed once by `run --fault`.
static PROCESS: Armed = Armed::new();

/// Arms `fault` for this process; false if one was already armed.
pub fn arm(fault: Fault) -> bool {
    PROCESS.arm(fault)
}

/// [`Armed::double_vote`] for this process.
pub fn double_vote(view: Round) -> bool {
    PROCESS.double_vote(view)
}

/// A block ID other than `id`, for the conflicting vote.
pub fn other_block(id: sagittarius_types::BlockId) -> sagittarius_types::BlockId {
    let mut bytes = *id.as_bytes();
    bytes[0] ^= 0xff;
    sagittarius_types::BlockId::new(sagittarius_types::Digest::new(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faults_parse_and_fire_once() {
        assert_eq!("double-vote=7".parse(), Ok(Fault::DoubleVote(7)));
        assert!("double-vote=x".parse::<Fault>().is_err());
        assert!("other=1".parse::<Fault>().is_err());
        // Not the process's own: other tests in this binary send votes.
        let armed = Armed::new();
        assert!(!armed.double_vote(Round::new(9)), "nothing armed");
        assert!(armed.arm(Fault::DoubleVote(7)));
        assert!(!armed.arm(Fault::DoubleVote(1)), "armed once");
        assert!(!armed.double_vote(Round::new(6)));
        assert!(armed.double_vote(Round::new(8)));
        assert!(!armed.double_vote(Round::new(9)), "fires once");
        let id = sagittarius_types::BlockId::new(sagittarius_types::Digest::new([3; 32]));
        assert_ne!(other_block(id), id);
    }
}
