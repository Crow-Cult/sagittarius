//! Consensus core for Sagittarius (M2).
//!
//! - [`BlockTree`] (E2.3): validated blocks above a pruning root, the
//!   certificate index and `high_qc` (T1), H1 evidence for conflicting
//!   certificates, bounded orphan buffering and fetch requests.
//! - [`Engine`] and [`ConsensusState`] (E2.4): the pure reducer
//!   `transition(state, input) -> (state, effects)` wiring the pacemaker,
//!   the safety rules, and the tree to the protocol's transition table.
//!
//! Deterministic and free of I/O: ordered maps only, no clock, no randomness.
//! Depends on `sagittarius-types`, `sagittarius-safety`, and
//! `sagittarius-pacemaker`.

mod orphans;
mod reducer;
mod tree;
mod votes;

pub use reducer::{ConsensusState, Effect, Engine, FinalityRecord, Input, Transition, VOTE_WINDOW};
pub use tree::{BlockTree, FetchRequest, PathError, Rejection, TreeEvents, TreeLimits};
