//! Genesis configuration and local node settings.
//!
//! The genesis config is consensus data: its canonical bytes define the chain
//! ID, and every node of a network must hold the same bytes. Local settings are
//! per-node and never hashed.

mod genesis;
mod local;

pub use genesis::{GenesisBuilder, GenesisConfig, GenesisError, ValidatedGenesis};
pub use local::{LocalSettings, LogLevel, UnknownLogLevel};
