//! Deterministic simulator for Sagittarius (M3).
//!
//! The core (D-48) is generic and depends only on `sagittarius-types` and
//! BLAKE3: a virtual clock ([`Scheduler`]), the simulator's only randomness
//! ([`Rng`], D-56), network models including the fault [`Timeline`] with GST
//! (D-50, D-59), [`Cluster`] lifecycles with crashes, bounded per-sender
//! lanes (D-58), external event [`Source`]s, and an event budget, a BLAKE3
//! digest chain over every delivered event ([`Trace`], D-51), bounded queues,
//! and text [`Fixture`]s. Nodes plug in through [`SimNode`].
//!
//! With the default `scenarios` feature, [`scenarios`] runs the real M2
//! reducer as a `SimNode`, with its journal, block store, and transaction
//! queue, fed by seeded clients. Build with `--no-default-features` to check
//! that the core stands alone.
//!
//! Test infrastructure only: it uses the non-production test kit keys.

pub mod cluster;
pub mod fixture;
pub mod minimize;
pub mod network;
pub mod node;
pub mod queue;
pub mod rng;
pub mod scheduler;
pub mod trace;

#[cfg(feature = "scenarios")]
pub mod scenarios;

pub use cluster::{Cluster, DEFAULT_LANE_CAPACITY, NetStats, Overflow, Slot, Source, Stop, View};
pub use fixture::{Fixture, FixtureError};
pub use minimize::minimize;
pub use network::{FixedDelay, Network, Phase, Timeline};
pub use node::{Ctx, NodeEvent, NodeIndex, SimNode, TimerHandle};
pub use queue::BoundedQueue;
pub use rng::Rng;
pub use scheduler::{Key, Scheduler};
pub use trace::{Divergence, Trace};
