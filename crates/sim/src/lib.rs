//! Deterministic simulator for Sagittarius (M3).
//!
//! The core (D-48) is generic and depends only on `sagittarius-types` and
//! BLAKE3: a virtual clock ([`Scheduler`]), the simulator's only randomness
//! ([`Rng`], D-56), a [`Network`] model, [`Cluster`] lifecycles with crashes
//! and an event budget, a BLAKE3 digest chain over every delivered event
//! ([`Trace`], D-51), and text [`Fixture`]s. Nodes plug in through
//! [`SimNode`].
//!
//! With the default `scenarios` feature, [`scenarios`] runs the real M2
//! reducer as a `SimNode`. Build with `--no-default-features` to check that
//! the core stands alone.
//!
//! Test infrastructure only: it uses the non-production test kit keys.

pub mod cluster;
pub mod fixture;
pub mod network;
pub mod node;
pub mod rng;
pub mod scheduler;
pub mod trace;

#[cfg(feature = "scenarios")]
pub mod scenarios;

pub use cluster::{Cluster, Slot, Stop};
pub use fixture::{Fixture, FixtureError};
pub use network::{FixedDelay, Network};
pub use node::{Ctx, NodeEvent, NodeIndex, SimNode, TimerHandle};
pub use rng::Rng;
pub use scheduler::{Key, Scheduler};
pub use trace::{Divergence, Trace};
