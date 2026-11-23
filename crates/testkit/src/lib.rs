//! Test support for Sagittarius. **Not for production use.**
//!
//! Keys are derived from public one-byte seeds, and the mocks keep everything
//! in memory. Production crates must never depend on this crate except as a
//! dev-dependency.

pub mod mocks;
mod network;

pub use network::{EXTRA_SEED, TestNetwork, signer};
