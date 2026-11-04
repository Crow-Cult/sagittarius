//! The Sagittarius validator runtime (M4).
//!
//! [`start`] recovers a node from its data directory (D-85) and runs its
//! reducer on a Tokio task, executing effects over the authenticated
//! transport, the safety journal, the block store, the toy executor, and
//! timers (D-82). Committed ranges are served by the shared server (D-83);
//! fetches are routed to connected peers and accept answers only from the
//! peer asked (D-84). The binary, configuration, and operations come in E4.5.

pub mod fetch;
pub mod runtime;

pub use runtime::{NodeError, NodeHandle, NodeSpec, Status, start};
