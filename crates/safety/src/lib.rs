//! Safety rules and durable signing intents for Sagittarius (E2.2, SAFE-01).
//!
//! This crate holds the safety-critical half of the protocol
//! (`docs/protocol.md`, "Safety argument"): one vote per view
//! (`last_voted_view` strictly increases), the vote rule
//! `justify.view >= locked_qc.view`, the lock update `locked_qc := justify`
//! when voting, one proposal per round, and the halt on conflicting
//! certificates (H1).
//!
//! No statement is signed unless the safety state that authorizes it is
//! durable first, and recovery restores the exact authorized statement, so a
//! crash at any point never leads to two conflicting signatures. See
//! [`SafetyRules`] for the handshake.
//!
//! Deterministic, no I/O: the journal, the signer, and the clock belong to the
//! runtime. Depends only on `sagittarius-types`.

// D-185: no float arithmetic in core crates (tests may use it).
#![cfg_attr(not(test), deny(clippy::float_arithmetic))]

mod rules;
mod state;

pub use rules::{
    CompletionError, DurableIntent, MAX_PENDING, NotAMember, Recovered, RecoveryError, Refusal,
    SafetyConfig, SafetyIntent, SafetyRules, Signed,
};
pub use state::{Authorization, HaltEvidence, RECORD_VERSION, SafetyRecord, SafetyState};
