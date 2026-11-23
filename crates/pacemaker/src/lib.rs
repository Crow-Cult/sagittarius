//! Logical pacemaker for Sagittarius (E2.1, part of CORE-01).
//!
//! Implements the liveness half of the protocol (`docs/protocol.md`):
//! view entry on certificate evidence (E1), the view timer with ×1.5 backoff
//! (D-14), the HotStuff-2 leader wait with its adaptive deadline (P1, P1a, P1b;
//! D-22), and timeout handling up to timeout certificates (O1, O2, T2).
//!
//! The pacemaker is a deterministic state machine over verified inputs. It
//! reads no clock and performs no I/O: it returns [`Action`]s, timer requests
//! for the runtime and protocol requests for the consensus reducer, which
//! owns certificates, blocks, and every signature. Nothing here is
//! safety-critical: the safety argument rests on the vote, lock, and commit
//! rules alone, so a pacemaker bug can stall the chain but cannot fork it.
//!
//! Depends only on `sagittarius-types`, as the architecture requires.

// D-185: no float arithmetic in core crates (tests may use it).
#![cfg_attr(not(test), deny(clippy::float_arithmetic))]

mod collector;
mod pacemaker;
mod timer;

pub use pacemaker::{
    Action, Entry, Env, LeaderSchedule, Pacemaker, PacemakerConfig, StopReason, TimerKind,
};
pub use timer::ViewTiming;
