//! Assets, markets and the exchange's fixed parameters (D-111, D-115 to
//! D-118). All of it comes from the application genesis.

use std::collections::BTreeMap;
use std::fmt;

use sagittarius_types::{AccountId, Decode, DecodeError, Encode, Reader, codec::encode_bytes};

use crate::types::{AssetId, Limits, MarketId};

/// Highest maker or taker fee, in basis points (10%).
pub const MAX_FEE_BPS: u16 = 1_000;
/// Longest asset symbol, in bytes.
pub const MAX_SYMBOL: usize = 16;

/// An asset: `id u32 ‖ symbol Bytes ‖ decimals u8`. Decimals are for display
/// only; amounts are base units.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asset {
    pub id: AssetId,
    pub symbol: Vec<u8>,
    pub decimals: u8,
}

impl Encode for Asset {
    fn encode(&self, out: &mut Vec<u8>) {
        self.id.encode(out);
        encode_bytes(&self.symbol, out);
        self.decimals.encode(out);
    }
}

impl Decode for Asset {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            id: AssetId::decode(reader)?,
            symbol: reader.bytes()?.to_vec(),
            decimals: u8::decode(reader)?,
        })
    }
}

/// A spot market (D-111): prices are ticks, sizes are lots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Market {
    pub id: MarketId,
    pub base: AssetId,
    pub quote: AssetId,
    /// Base units per lot.
    pub lot_size: u64,
    /// Quote units per lot per tick.
    pub tick_value: u64,
    /// Smallest order, in lots.
    pub min_lots: u64,
    pub maker_fee_bps: u16,
    pub taker_fee_bps: u16,
}

impl Market {
    /// `lots · lot_size`, if it fits `u64`.
    pub fn base_amount(&self, lots: u64) -> Option<u64> {
        lots.checked_mul(self.lot_size)
    }

    /// `price · lots · tick_value`, if it fits `u64`.
    pub fn quote_amount(&self, price: u64, lots: u64) -> Option<u64> {
        let wide = u128::from(price)
            .checked_mul(u128::from(lots))?
            .checked_mul(u128::from(self.tick_value))?;
        u64::try_from(wide).ok()
    }
}

impl Encode for Market {
    fn encode(&self, out: &mut Vec<u8>) {
        self.id.encode(out);
        self.base.encode(out);
        self.quote.encode(out);
        self.lot_size.encode(out);
        self.tick_value.encode(out);
        self.min_lots.encode(out);
        self.maker_fee_bps.encode(out);
        self.taker_fee_bps.encode(out);
    }
}

impl Decode for Market {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            id: MarketId::decode(reader)?,
            base: AssetId::decode(reader)?,
            quote: AssetId::decode(reader)?,
            lot_size: u64::decode(reader)?,
            tick_value: u64::decode(reader)?,
            min_lots: u64::decode(reader)?,
            maker_fee_bps: u16::decode(reader)?,
            taker_fee_bps: u16::decode(reader)?,
        })
    }
}

/// `ceil(amount · bps / 10,000)` (D-115), never more than `amount`.
pub fn fee(amount: u64, bps: u16) -> u64 {
    let wide = (u128::from(amount) * u128::from(bps)).div_ceil(10_000);
    u64::try_from(wide).map_or(amount, |f| f.min(amount))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfigError {
    AssetsOutOfOrder,
    BadSymbol(AssetId),
    MarketsOutOfOrder,
    UnknownAsset(MarketId),
    SameAsset(MarketId),
    ZeroParameter(MarketId),
    FeeTooHigh(MarketId),
    ZeroLimit,
    /// An unknown bond asset, a zero minimum or window, or unbonding no
    /// longer than the evidence window (D-217, D-218).
    Bonding,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AssetsOutOfOrder => write!(f, "asset IDs not strictly ascending"),
            Self::BadSymbol(a) => write!(f, "asset {} symbol not 1 to 16 bytes", a.0),
            Self::MarketsOutOfOrder => write!(f, "market IDs not strictly ascending"),
            Self::UnknownAsset(m) => write!(f, "market {} names an unknown asset", m.0),
            Self::SameAsset(m) => write!(f, "market {} trades an asset against itself", m.0),
            Self::ZeroParameter(m) => write!(f, "market {} has a zero lot, tick or minimum", m.0),
            Self::FeeTooHigh(m) => write!(f, "market {} fee above {MAX_FEE_BPS} bps", m.0),
            Self::ZeroLimit => write!(f, "a book limit is zero"),
            Self::Bonding => write!(
                f,
                "bonding: an unknown asset, a zero minimum or window, or unbonding not longer than the evidence window"
            ),
        }
    }
}

impl std::error::Error for ConfigError {}

/// Everything the engine reads but never changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    assets: BTreeMap<AssetId, Asset>,
    markets: BTreeMap<MarketId, Market>,
    fee_account: AccountId,
    faucet: Option<AccountId>,
    limits: Limits,
    /// Protocol version 5's bond parameters (D-217, D-218), from genesis.
    bonding: Option<Bonding>,
}

/// What genesis fixes for bonds and slashing (D-217, D-218, D-220).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bonding {
    /// The asset bonds are held in.
    pub asset: AssetId,
    /// A member with less bonded leaves the set at a boundary (D-217).
    pub min_bond: u64,
    /// W: how long, by block time, evidence is accepted (D-218).
    pub evidence_window_ms: u64,
    /// U: how long unbonding takes; more than W (D-218, D-220).
    pub unbonding_ms: u64,
}

impl Config {
    /// Checks the genesis rules: IDs strictly ascending, symbols of 1 to 16
    /// bytes, markets over two distinct known assets with positive lot, tick
    /// value and minimum, fees at most [`MAX_FEE_BPS`], positive limits.
    pub fn new(
        assets: Vec<Asset>,
        markets: Vec<Market>,
        fee_account: AccountId,
        faucet: Option<AccountId>,
        limits: Limits,
    ) -> Result<Self, ConfigError> {
        if !assets.windows(2).all(|w| w[0].id < w[1].id) {
            return Err(ConfigError::AssetsOutOfOrder);
        }
        if !markets.windows(2).all(|w| w[0].id < w[1].id) {
            return Err(ConfigError::MarketsOutOfOrder);
        }
        if let Some(a) = assets
            .iter()
            .find(|a| a.symbol.is_empty() || a.symbol.len() > MAX_SYMBOL)
        {
            return Err(ConfigError::BadSymbol(a.id));
        }
        let assets: BTreeMap<_, _> = assets.into_iter().map(|a| (a.id, a)).collect();
        for m in &markets {
            if !assets.contains_key(&m.base) || !assets.contains_key(&m.quote) {
                return Err(ConfigError::UnknownAsset(m.id));
            }
            if m.base == m.quote {
                return Err(ConfigError::SameAsset(m.id));
            }
            if m.lot_size == 0 || m.tick_value == 0 || m.min_lots == 0 {
                return Err(ConfigError::ZeroParameter(m.id));
            }
            if m.maker_fee_bps > MAX_FEE_BPS || m.taker_fee_bps > MAX_FEE_BPS {
                return Err(ConfigError::FeeTooHigh(m.id));
            }
        }
        if limits.max_open_per_account == 0
            || limits.max_orders_per_side == 0
            || limits.match_limit == 0
        {
            return Err(ConfigError::ZeroLimit);
        }
        Ok(Self {
            assets,
            markets: markets.into_iter().map(|m| (m.id, m)).collect(),
            fee_account,
            faucet,
            limits,
            bonding: None,
        })
    }

    /// With protocol version 5's bonds (D-217): the asset must exist, the
    /// minimum and the evidence window be positive, and unbonding take
    /// longer than the window.
    pub fn with_bonding(mut self, bonding: Bonding) -> Result<Self, ConfigError> {
        if !self.assets.contains_key(&bonding.asset)
            || bonding.min_bond == 0
            || bonding.evidence_window_ms == 0
            || bonding.unbonding_ms <= bonding.evidence_window_ms
        {
            return Err(ConfigError::Bonding);
        }
        self.bonding = Some(bonding);
        Ok(self)
    }

    /// Version 5's bond parameters; `None` before version 5.
    pub fn bonding(&self) -> Option<&Bonding> {
        self.bonding.as_ref()
    }

    pub fn asset(&self, id: AssetId) -> Option<&Asset> {
        self.assets.get(&id)
    }

    pub fn market(&self, id: MarketId) -> Option<&Market> {
        self.markets.get(&id)
    }

    pub fn assets(&self) -> impl Iterator<Item = &Asset> {
        self.assets.values()
    }

    pub fn markets(&self) -> impl Iterator<Item = &Market> {
        self.markets.values()
    }

    /// Receives every fee (D-115).
    pub fn fee_account(&self) -> AccountId {
        self.fee_account
    }

    /// The only account that may mint (D-116); `None` disables minting.
    pub fn faucet(&self) -> Option<AccountId> {
        self.faucet
    }

    pub fn limits(&self) -> Limits {
        self.limits
    }
}
