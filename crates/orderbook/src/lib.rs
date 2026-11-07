//! Spot order-book engine for Sagittarius (M5, E5.2).
//!
//! The specification is `docs/orderbook.md` (D-111 to D-118); this crate
//! owns everything in it except the transaction envelope, nonces checks and
//! genesis bytes, which the executor adds (D-119). [`Exchange`] holds
//! balances, supplies, nonces and the books (D-120), applies a block's
//! admitted actions in the D-112 phases, and keeps the `LtHash16` accumulator
//! (D-99) over its state elements.
//!
//! Deterministic and free of I/O: integers only, ordered maps only, no clock.
//! Depends only on `sagittarius-types` and, for the accumulator,
//! `sagittarius-execution`.

pub mod action;
mod book;
pub mod config;
pub mod element;
mod exchange;
pub mod receipt;
pub mod types;

pub use action::{Action, Body, MAX_ACTIONS, Phase};
pub use book::Resting;
pub use config::{Asset, Config, ConfigError, MAX_FEE_BPS, Market, fee};
pub use exchange::{Admitted, Balance, Exchange, OrderView, SNAPSHOT_VERSION};
pub use receipt::{ActionResult, End, Fill, Reason};
pub use types::{AssetId, Limits, MarketId, OrderId, Side, Tif};
