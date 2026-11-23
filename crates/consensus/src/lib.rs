//! Consensus core for Sagittarius (M2).
//!
//! - [`BlockTree`] (E2.3): validated blocks above a pruning root, the
//!   certificate index and `high_qc` (T1), H1 evidence for conflicting
//!   certificates, bounded orphan buffering and fetch requests.
//! - [`Engine`] and [`ConsensusState`] (E2.4): the pure reducer
//!   `transition(state, input) -> (state, effects)` wiring the pacemaker,
//!   the safety rules, and the tree to the protocol's transition table.
//! - [`serve_committed`] (D-83): the answer to a committed-range request,
//!   from any [`sagittarius_types::BlockStore`].
//! - [`StateCertifier`] (D-127): state votes into state certificates, and
//!   own roots checked against them; outside the reducer.
//!
//! Deterministic and free of I/O: ordered maps only, no clock, no randomness.
//! Depends on `sagittarius-types`, `sagittarius-safety`, and
//! `sagittarius-pacemaker`.

// D-185: no float arithmetic in core crates (tests may use it).
#![cfg_attr(not(test), deny(clippy::float_arithmetic))]

pub mod certify;
mod orphans;
mod reducer;
pub mod reputation;
mod sync;
mod tree;
mod votes;

pub use certify::{Certified, StateCertifier};
pub use reducer::{ConsensusState, Effect, Engine, FinalityRecord, Input, Transition, VOTE_WINDOW};
pub use reputation::{Activity, ChainMeta, FixedLeader, ProposerRule, Reputation, WINDOW};
pub use sync::{Committed, CommittedError, serve_committed, verify_committed};
pub use tree::{BlockTree, FetchRequest, PathError, Rejection, TreeEvents, TreeLimits};
