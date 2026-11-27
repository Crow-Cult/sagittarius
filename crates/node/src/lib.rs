//! The Sagittarius validator runtime (M4).
//!
//! [`start`] recovers a node from its data directory (D-85) and runs its
//! reducer on a Tokio task, executing effects over the authenticated
//! transport, the safety journal, the block store, the toy executor, and
//! timers (D-82). Committed ranges are served by the shared server (D-83);
//! fetches are routed to connected peers and accept answers only from the
//! peer asked (D-84). Transactions enter through the HTTP endpoint (D-88) or
//! gossip (D-87) into the mempool (D-86), which fills proposals. The binary,
//! configuration, and operations come in E4.5.

pub mod api;
mod checkpoint_sync;
pub mod client;
pub mod config;
pub mod entries;
pub mod evidence;
#[cfg(feature = "faults")]
pub mod faults;
pub mod fetch;
pub mod keys;
pub mod preverify;
pub mod proofs;
pub mod reads;
pub mod runtime;
pub mod samples;
pub mod set_change;

pub use runtime::{NodeError, NodeHandle, NodeSpec, Status, start};
