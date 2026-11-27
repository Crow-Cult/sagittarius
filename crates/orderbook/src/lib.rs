//! Spot order-book engine for Sagittarius (M5, E5.2 and E5.3).
//!
//! The specification is `docs/orderbook.md` (D-111 to D-118, D-123,
//! D-124). [`Exchange`] holds
//! balances, supplies, nonces and the books (D-120), applies a block's
//! admitted actions in the D-112 phases, and keeps the `LtHash16` accumulator
//! (D-99) over its state elements. [`ExchangeExecutor`] puts it behind the
//! `Executor` interface: D-17 envelopes, D-61 admission, receipts, the state
//! root, and checkpoints; [`ExchangeGenesis`] is its application genesis.
//!
//! Deterministic and free of I/O: integers only, ordered maps only, no clock.
//! Depends only on `sagittarius-types` and, for the accumulator,
//! `sagittarius-execution`.

// D-185: no float arithmetic in core crates (tests may use it).
#![cfg_attr(not(test), deny(clippy::float_arithmetic))]

pub mod action;
mod book;
pub mod config;
pub mod element;
mod exchange;
mod executor;
pub mod genesis;
pub mod receipt;
pub mod trades;
pub mod types;
pub mod wallet;

pub use action::{Action, Body, MAX_ACTIONS, Phase};
pub use book::Resting;
pub use config::{Asset, Bonding, Config, ConfigError, MAX_FEE_BPS, Market, fee};
pub use exchange::{
    Admitted, Balance, Caught, EpochTimes, Exchange, FLOOR_PPB, GenesisStake, MULTIPLIER,
    OrderView, PPB, RegistrationOutcome, SNAPSHOT_VERSION, SNAPSHOT_VERSION_AGENTS,
    SNAPSHOT_VERSION_STAKE, SNAPSHOT_VERSION_SYSTEM, StakeRefusal,
};
pub use executor::{EvidenceOutcome, ExchangeExecutor, ExchangeReceipt};
pub use genesis::{
    BondGenesis, DEVNET_BTC, DEVNET_MARKET, DEVNET_USDC, ExchangeGenesis, GENESIS_MAX_BYTES,
    GenesisBalance, GenesisError,
};
pub use receipt::{ActionResult, End, Fill, Reason};
pub use trades::{Cursor, PER_ACCOUNT, PER_MARKET, Page, Trade, TradeLog};
pub use types::{AssetId, Limits, MarketId, OrderId, Side, Tif};
pub use wallet::{
    AGENT_LIFETIME_MS, AgentRecord, AgentRefusal, AgentTransaction, BOND_NOTICE, BOND_TYPE,
    MAX_AGENTS, UNBOND_TYPE, Wallet, WalletAction, WalletOp, WalletOutcome,
};
