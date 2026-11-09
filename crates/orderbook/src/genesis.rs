//! The exchange's application genesis (D-116, D-117, D-123).
//!
//! ```text
//! ExchangeGenesis = Vec<Asset> ‖ Vec<Market>
//!                 ‖ Vec<account [32] ‖ asset u32 ‖ amount u64>   (strictly ascending)
//!                 ‖ fee_account [32] ‖ faucet Option<public key [32]>
//! ```
//!
//! It is carried by a protocol version 1 genesis config after the tag
//! `0x01`; the chain ID covers it.

use std::fmt;

use sagittarius_types::{
    AccountId, Decode, DecodeError, Encode, Hasher, PublicKeyBytes, Reader, account_id,
};

use crate::config::{Asset, Config, ConfigError, MAX_SYMBOL, Market};
use crate::exchange::Exchange;
use crate::types::{AssetId, Limits, MarketId};

/// The devnet assets and market (D-125).
pub const DEVNET_BTC: AssetId = AssetId(0);
pub const DEVNET_USDC: AssetId = AssetId(1);
pub const DEVNET_MARKET: MarketId = MarketId(0);

/// One genesis balance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct GenesisBalance {
    pub account: AccountId,
    pub asset: AssetId,
    pub amount: u64,
}

impl Encode for GenesisBalance {
    fn encode(&self, out: &mut Vec<u8>) {
        self.account.encode(out);
        self.asset.encode(out);
        self.amount.encode(out);
    }
}

impl Decode for GenesisBalance {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            account: AccountId::decode(reader)?,
            asset: AssetId::decode(reader)?,
            amount: u64::decode(reader)?,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExchangeGenesis {
    pub assets: Vec<Asset>,
    pub markets: Vec<Market>,
    pub balances: Vec<GenesisBalance>,
    /// Receives every fee (D-115).
    pub fee_account: AccountId,
    /// The key whose account may mint (D-116); `None` disables minting.
    pub faucet: Option<PublicKeyBytes>,
}

/// The longest byte string an exchange genesis holds: an asset symbol.
pub const GENESIS_MAX_BYTES: u32 = 16;
const _: () = assert!(GENESIS_MAX_BYTES as usize == MAX_SYMBOL);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GenesisError {
    Config(ConfigError),
    Balances(&'static str),
}

impl fmt::Display for GenesisError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Config(e) => write!(f, "exchange config: {e}"),
            Self::Balances(why) => write!(f, "exchange genesis balances: {why}"),
        }
    }
}

impl std::error::Error for GenesisError {}

impl ExchangeGenesis {
    /// The devnet exchange (D-125): BTC (8 decimals) against USDC (6), one
    /// market with 0.0001 BTC lots and a 0.01 USDC price step, maker 10 and
    /// taker 20 basis points; every `funded` account holds `amount` of both
    /// assets. Fees go to a fixed account no key controls.
    pub fn devnet(
        funded: impl IntoIterator<Item = AccountId>,
        amount: u64,
        faucet: Option<PublicKeyBytes>,
    ) -> Self {
        let mut accounts: Vec<AccountId> = funded.into_iter().collect();
        accounts.sort();
        accounts.dedup();
        let balances = accounts
            .into_iter()
            .flat_map(|account| {
                [DEVNET_BTC, DEVNET_USDC].map(|asset| GenesisBalance {
                    account,
                    asset,
                    amount,
                })
            })
            .filter(|b| b.amount > 0)
            .collect();
        Self {
            assets: vec![
                Asset {
                    id: DEVNET_BTC,
                    symbol: b"BTC".to_vec(),
                    decimals: 8,
                },
                Asset {
                    id: DEVNET_USDC,
                    symbol: b"USDC".to_vec(),
                    decimals: 6,
                },
            ],
            markets: vec![Market {
                id: DEVNET_MARKET,
                base: DEVNET_BTC,
                quote: DEVNET_USDC,
                lot_size: 10_000,
                tick_value: 1,
                min_lots: 1,
                maker_fee_bps: 10,
                taker_fee_bps: 20,
            }],
            balances,
            fee_account: AccountId::new(sagittarius_types::Digest::new([0xFE; 32])),
            faucet,
        }
    }

    /// The engine's configuration, with the D-118 limits.
    pub fn config(&self, hasher: &impl Hasher) -> Result<Config, GenesisError> {
        Config::new(
            self.assets.clone(),
            self.markets.clone(),
            self.fee_account,
            self.faucet.map(|key| account_id(hasher, &key)),
            Limits::D118,
        )
        .map_err(GenesisError::Config)
    }

    /// The state at height 0: the genesis balances, nothing else.
    pub fn exchange(&self, hasher: &impl Hasher) -> Result<Exchange, GenesisError> {
        let balances: Vec<_> = self
            .balances
            .iter()
            .map(|b| (b.account, b.asset, b.amount))
            .collect();
        Exchange::genesis(self.config(hasher)?, hasher, &balances).map_err(|e| match e {
            DecodeError::Invalid(why) => GenesisError::Balances(why),
            _ => GenesisError::Balances("not canonical"),
        })
    }
}

impl Encode for ExchangeGenesis {
    fn encode(&self, out: &mut Vec<u8>) {
        self.assets.encode(out);
        self.markets.encode(out);
        self.balances.encode(out);
        self.fee_account.encode(out);
        self.faucet.encode(out);
    }
}

impl Decode for ExchangeGenesis {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            assets: Vec::decode(reader)?,
            markets: Vec::decode(reader)?,
            balances: Vec::decode(reader)?,
            fee_account: AccountId::decode(reader)?,
            faucet: Option::decode(reader)?,
        })
    }
}
