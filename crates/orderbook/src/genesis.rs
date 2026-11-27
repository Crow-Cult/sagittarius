//! The exchange's application genesis (D-116, D-117, D-123).
//!
//! ```text
//! ExchangeGenesis = Vec<Asset> ‖ Vec<Market>
//!                 ‖ Vec<account [32] ‖ asset u32 ‖ amount u64>   (strictly ascending)
//!                 ‖ fee_account [32] ‖ faucet Option<public key [32]>
//! ExchangeGenesis v5 = ExchangeGenesis ‖ BondGenesis                    (D-220)
//! BondGenesis     = bond_asset u32 ‖ min_bond u64 ‖ evidence_window_ms u64 ‖ unbonding_ms u64
//!                 ‖ Vec<validator [32] ‖ operator [32] ‖ bond u64>   (IDs strictly ascending)
//! ```
//!
//! It is carried by a protocol version 1 genesis config after the tag
//! `0x01`; the chain ID covers it.

use std::fmt;

use sagittarius_types::{
    AccountId, Decode, DecodeError, Encode, Hasher, PROTOCOL_V5, PublicKeyBytes, Reader,
    ValidatorId, account_id,
};

use crate::config::{Asset, Bonding, Config, ConfigError, MAX_SYMBOL, Market};
use crate::exchange::{Exchange, GenesisStake};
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
    /// Protocol version 5's bonds (D-217, D-220); `None` before.
    pub bonding: Option<BondGenesis>,
}

/// Genesis's bond section (D-220).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BondGenesis {
    pub bonding: Bonding,
    /// Every genesis validator, registered and bonded, IDs ascending.
    pub validators: Vec<GenesisStake>,
}

impl Encode for GenesisStake {
    fn encode(&self, out: &mut Vec<u8>) {
        self.validator.encode(out);
        self.operator.encode(out);
        self.bond.encode(out);
    }
}

impl Decode for GenesisStake {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            validator: ValidatorId::decode(reader)?,
            operator: AccountId::decode(reader)?,
            bond: u64::decode(reader)?,
        })
    }
}

impl Encode for BondGenesis {
    fn encode(&self, out: &mut Vec<u8>) {
        self.bonding.asset.encode(out);
        self.bonding.min_bond.encode(out);
        self.bonding.evidence_window_ms.encode(out);
        self.bonding.unbonding_ms.encode(out);
        self.validators.encode(out);
    }
}

impl Decode for BondGenesis {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            bonding: Bonding {
                asset: AssetId::decode(reader)?,
                min_bond: u64::decode(reader)?,
                evidence_window_ms: u64::decode(reader)?,
                unbonding_ms: u64::decode(reader)?,
            },
            validators: Vec::decode(reader)?,
        })
    }
}

impl BondGenesis {
    /// Exactly `genesis_validators` (IDs ascending), each bonded at least the
    /// minimum (D-217).
    pub fn check(&self, genesis_validators: &[ValidatorId]) -> Result<(), GenesisError> {
        let ids: Vec<ValidatorId> = self.validators.iter().map(|s| s.validator).collect();
        if ids != genesis_validators {
            return Err(GenesisError::Bonds("not exactly the genesis validators"));
        }
        if self
            .validators
            .iter()
            .any(|s| s.bond < self.bonding.min_bond)
        {
            return Err(GenesisError::Bonds("a bond below the minimum"));
        }
        Ok(())
    }
}

/// The longest byte string an exchange genesis holds: an asset symbol.
pub const GENESIS_MAX_BYTES: u32 = 16;
const _: () = assert!(GENESIS_MAX_BYTES as usize == MAX_SYMBOL);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GenesisError {
    Config(ConfigError),
    Balances(&'static str),
    /// Version 5's bond section (D-220).
    Bonds(&'static str),
}

impl fmt::Display for GenesisError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Config(e) => write!(f, "exchange config: {e}"),
            Self::Balances(why) => write!(f, "exchange genesis balances: {why}"),
            Self::Bonds(why) => write!(f, "exchange genesis bonds: {why}"),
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
            bonding: None,
        }
    }

    /// The engine's configuration, with the D-118 limits.
    pub fn config(&self, hasher: &impl Hasher) -> Result<Config, GenesisError> {
        let config = Config::new(
            self.assets.clone(),
            self.markets.clone(),
            self.fee_account,
            self.faucet.map(|key| account_id(hasher, &key)),
            Limits::D118,
        )
        .map_err(GenesisError::Config)?;
        match &self.bonding {
            None => Ok(config),
            Some(b) => config.with_bonding(b.bonding).map_err(GenesisError::Config),
        }
    }

    /// The state at height 0: the genesis balances, nothing else.
    pub fn exchange(&self, hasher: &impl Hasher) -> Result<Exchange, GenesisError> {
        let balances: Vec<_> = self
            .balances
            .iter()
            .map(|b| (b.account, b.asset, b.amount))
            .collect();
        let mut exchange =
            Exchange::genesis(self.config(hasher)?, hasher, &balances).map_err(|e| match e {
                DecodeError::Invalid(why) => GenesisError::Balances(why),
                _ => GenesisError::Balances("not canonical"),
            })?;
        if let Some(b) = &self.bonding {
            if !b
                .validators
                .windows(2)
                .all(|w| w[0].validator < w[1].validator)
            {
                return Err(GenesisError::Bonds("validators not strictly ascending"));
            }
            exchange
                .genesis_stake(&b.validators)
                .map_err(|_| GenesisError::Bonds("supply exceeds u64"))?;
            exchange.commit(hasher);
        }
        Ok(exchange)
    }

    /// Decodes the section of a genesis of `protocol_version`: from version
    /// 5 it ends with the bond section (D-220).
    ///
    /// # Errors
    ///
    /// As [`Decode`].
    pub fn decode_for(reader: &mut Reader<'_>, protocol_version: u16) -> Result<Self, DecodeError> {
        let mut genesis = Self::decode(reader)?;
        if protocol_version >= PROTOCOL_V5 {
            genesis.bonding = Some(BondGenesis::decode(reader)?);
        }
        Ok(genesis)
    }
}

impl Encode for ExchangeGenesis {
    fn encode(&self, out: &mut Vec<u8>) {
        self.assets.encode(out);
        self.markets.encode(out);
        self.balances.encode(out);
        self.fee_account.encode(out);
        self.faucet.encode(out);
        if let Some(b) = &self.bonding {
            b.encode(out);
        }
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
            bonding: None,
        })
    }
}
