//! Genesis configuration and local node settings.
//!
//! The genesis config is consensus data: its canonical bytes define the chain
//! ID, and every node of a network must hold the same bytes. Local settings are
//! per-node and never hashed.

mod app;
mod genesis;
mod local;

pub use app::AppExecutor;
pub use genesis::{
    Application, DEFAULT_EPOCH_LENGTH, EPOCH_LENGTH_UNIT, GenesisBuilder, GenesisConfig,
    GenesisError, MAX_PROTOCOL_VERSION, ValidatedGenesis,
};
pub use local::{LocalSettings, LogLevel, UnknownLogLevel};
