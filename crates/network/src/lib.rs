//! Peer transport for Sagittarius validators (E4.1).
//!
//! - [`frame`]: length-prefixed canonical messages with per-kind caps (D-76);
//! - [`identity`] and [`channel`]: Noise XX sessions whose static keys are
//!   bound to validator consensus keys (D-75);
//! - [`transport`]: one ordered session per validator pair, bounded queues
//!   that survive reconnects, per-peer inbound lanes, and reconnection with
//!   backoff (D-77).
//!
//! An I/O adapter: it uses Tokio (D-74) and never enters the core crates.

pub mod channel;
pub mod frame;
pub mod identity;
pub mod transport;

pub use channel::{ChannelError, Local, NoiseKeys};
pub use frame::FrameLimits;
pub use identity::Identity;
pub use transport::{Config, Inbound, PeerSnapshot, SendError, Transport};
