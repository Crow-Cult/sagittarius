use std::fmt;

use sagittarius_crypto::{
    Blake3Hasher, Blake3IdScheme, KeyError, digest, leader, validate_public_key, validator_set_hash,
};
use sagittarius_orderbook::{
    ExchangeGenesis, GENESIS_MAX_BYTES, GenesisError as ExchangeGenesisError,
};
use sagittarius_types::{
    BlockId, BlockValidator, CertVerifier, ChainId, Decode, DecodeError, DecodeLimits, Digest,
    Domain, Encode, EpochNumber, Height, LimitsError, MAX_VALIDATORS, PROTOCOL_V2, PROTOCOL_V3,
    PROTOCOL_V4, PROTOCOL_V5, PROTOCOL_VERSION, ProtocolContext, ProtocolLimits, PublicKeyBytes,
    Reader, Round, Timing, TimingError, Validator, ValidatorEntry, ValidatorIdScheme, ValidatorSet,
    ValidatorSetError, Verifier, VotingPower, Wire, decode_exact, entries_hash, genesis_id,
};

/// The highest protocol version this implementation accepts; version 1
/// adds the application section (D-123), version 2 the epoch length, block
/// timestamps and payload entry kinds (D-154), version 3 certificates of
/// the state tree (D-203), on the exchange only.
pub const MAX_PROTOCOL_VERSION: u16 = PROTOCOL_V5;

/// The default epoch length in blocks (D-150).
pub const DEFAULT_EPOCH_LENGTH: u64 = 10_000;

/// Epoch lengths are multiples of the checkpoint interval (D-150, D-100).
pub const EPOCH_LENGTH_UNIT: u64 = 1_000;

/// What the chain executes (D-123). Encoded only from protocol version 1:
/// `0x00` key-value, `0x01 ‖ ExchangeGenesis`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Application {
    /// The toy key-value executor (D-52); the only one in version 0.
    #[default]
    KeyValue,
    /// The spot exchange (M5).
    Exchange(ExchangeGenesis),
}

/// `protocol_version ‖ validators ‖ timing ‖ limits`, then from version 1
/// `‖ application`, then from version 2 `‖ epoch_length`; see
/// `docs/protocol.md`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GenesisConfig {
    pub protocol_version: u16,
    /// Epoch-zero validators, in ascending ID order.
    pub validators: Vec<ValidatorEntry>,
    pub timing: Timing,
    pub limits: ProtocolLimits,
    pub application: Application,
    /// Blocks per epoch (D-150); `Some` exactly from version 2.
    pub epoch_length: Option<u64>,
}

impl GenesisConfig {
    pub fn builder() -> GenesisBuilder {
        GenesisBuilder::default()
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        self.to_canonical_bytes()
    }

    /// The validator list is limited to [`MAX_VALIDATORS`]; the application
    /// section's sequences only by the input itself.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, DecodeError> {
        decode_exact(bytes, DecodeLimits::new(GENESIS_MAX_BYTES, u32::MAX))
    }

    /// `BLAKE3(ProtocolConfig domain, canonical bytes)`, computed whether or
    /// not the config is valid.
    pub fn chain_id(&self) -> ChainId {
        ChainId::new(digest(Domain::ProtocolConfig, &self.to_bytes()))
    }

    pub fn validate(&self) -> Result<ValidatedGenesis, GenesisError> {
        if self.protocol_version > MAX_PROTOCOL_VERSION {
            return Err(GenesisError::UnsupportedVersion(self.protocol_version));
        }
        match self.epoch_length {
            None if self.protocol_version < PROTOCOL_V2 => {}
            Some(length)
                if self.protocol_version >= PROTOCOL_V2
                    && length > 0
                    && length % EPOCH_LENGTH_UNIT == 0 => {}
            Some(_) if self.protocol_version >= PROTOCOL_V2 => {
                return Err(GenesisError::EpochLength(self.epoch_length));
            }
            _ => return Err(GenesisError::EpochLengthPresence(self.protocol_version)),
        }
        match &self.application {
            Application::KeyValue if self.protocol_version >= PROTOCOL_V3 => {
                return Err(GenesisError::TreeNeedsExchange);
            }
            Application::KeyValue => {}
            Application::Exchange(_) if self.protocol_version == PROTOCOL_VERSION => {
                return Err(GenesisError::ApplicationNeedsVersion1);
            }
            Application::Exchange(exchange) => {
                // D-220: version 5 exactly has the bond section, naming every
                // genesis validator.
                match &exchange.bonding {
                    None if self.protocol_version >= PROTOCOL_V5 => {
                        return Err(GenesisError::Exchange(ExchangeGenesisError::Bonds(
                            "version 5 needs the bond section",
                        )));
                    }
                    Some(_) if self.protocol_version < PROTOCOL_V5 => {
                        return Err(GenesisError::Exchange(ExchangeGenesisError::Bonds(
                            "bonds need version 5",
                        )));
                    }
                    Some(bonds) => {
                        let mut ids: Vec<_> = self.validators.iter().map(|v| v.id).collect();
                        ids.sort();
                        bonds.check(&ids).map_err(GenesisError::Exchange)?;
                    }
                    None => {}
                }
                exchange
                    .exchange(&Blake3Hasher)
                    .map_err(GenesisError::Exchange)?;
            }
        }
        for (index, entry) in self.validators.iter().enumerate() {
            validate_public_key(&entry.public_key)
                .map_err(|error| GenesisError::InvalidKey { index, error })?;
        }
        let validator_set =
            ValidatorSet::try_new(EpochNumber::ZERO, self.validators.clone(), &Blake3IdScheme)
                .map_err(GenesisError::ValidatorSet)?;
        self.timing.validate().map_err(GenesisError::Timing)?;
        self.limits.validate().map_err(GenesisError::Limits)?;

        let context = ProtocolContext::new(self.chain_id(), self.protocol_version);
        Ok(ValidatedGenesis {
            config: self.clone(),
            context,
            set_hash: validator_set_hash(&validator_set),
            validator_set,
            genesis_id: genesis_id(&Blake3Hasher, &context),
        })
    }
}

impl Encode for GenesisConfig {
    /// A version 0 config has no application section, so an exchange in it
    /// is not encoded; [`GenesisConfig::validate`] refuses that config.
    fn encode(&self, out: &mut Vec<u8>) {
        self.protocol_version.encode(out);
        self.validators.encode(out);
        self.timing.encode(out);
        self.limits.encode(out);
        if self.protocol_version > PROTOCOL_VERSION {
            match &self.application {
                Application::KeyValue => out.push(0),
                Application::Exchange(exchange) => {
                    out.push(1);
                    exchange.encode(out);
                }
            }
        }
        if self.protocol_version >= PROTOCOL_V2 {
            self.epoch_length.unwrap_or(0).encode(out);
        }
    }
}

impl Decode for GenesisConfig {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let protocol_version = u16::decode(reader)?;
        let count = u32::decode(reader)?;
        let max = u32::try_from(MAX_VALIDATORS).unwrap_or(u32::MAX);
        if count > max {
            return Err(DecodeError::LengthLimit { len: count, max });
        }
        let validators = (0..count)
            .map(|_| ValidatorEntry::decode(reader))
            .collect::<Result<_, _>>()?;
        let timing = Timing::decode(reader)?;
        let limits = ProtocolLimits::decode(reader)?;
        let application = if protocol_version > PROTOCOL_VERSION {
            match u8::decode(reader)? {
                0 => Application::KeyValue,
                1 => Application::Exchange(ExchangeGenesis::decode_for(reader, protocol_version)?),
                tag => {
                    return Err(DecodeError::InvalidTag {
                        type_name: "Application",
                        tag,
                    });
                }
            }
        } else {
            Application::KeyValue
        };
        let epoch_length = if protocol_version >= PROTOCOL_V2 {
            Some(u64::decode(reader)?)
        } else {
            None
        };
        Ok(Self {
            protocol_version,
            validators,
            timing,
            limits,
            application,
            epoch_length,
        })
    }
}

/// Builds a canonical config: derives each validator ID from its key and sorts.
#[derive(Clone, Debug, Default)]
pub struct GenesisBuilder {
    validators: Vec<ValidatorEntry>,
    timing: Timing,
    limits: ProtocolLimits,
    application: Application,
    protocol_version: Option<u16>,
    epoch_length: Option<u64>,
}

impl GenesisBuilder {
    #[must_use]
    pub fn validator(mut self, public_key: PublicKeyBytes, power: u64) -> Self {
        self.validators.push(ValidatorEntry {
            id: Blake3IdScheme.validator_id(&public_key),
            public_key,
            voting_power: VotingPower::new(power),
        });
        self
    }

    #[must_use]
    pub fn timing(mut self, timing: Timing) -> Self {
        self.timing = timing;
        self
    }

    #[must_use]
    pub fn limits(mut self, limits: ProtocolLimits) -> Self {
        self.limits = limits;
        self
    }

    /// Runs the spot exchange: protocol version 1 (D-123) unless overridden.
    #[must_use]
    pub fn exchange(mut self, genesis: ExchangeGenesis) -> Self {
        self.application = Application::Exchange(genesis);
        self
    }

    /// Overrides the default version (see [`Self::build`]).
    #[must_use]
    pub fn protocol_version(mut self, version: u16) -> Self {
        self.protocol_version = Some(version);
        self
    }

    /// Blocks per epoch from version 2; [`DEFAULT_EPOCH_LENGTH`] if unset.
    #[must_use]
    pub fn epoch_length(mut self, length: u64) -> Self {
        self.epoch_length = Some(length);
        self
    }

    /// Unless overridden, version 4 for the exchange (D-216): both state
    /// commitments certified (D-207), and wallet accounts with agents
    /// (D-212); version 2 for the key-value application, which has no state
    /// tree (D-174). Versions 0 to 3 stay available for existing chains. The
    /// epoch length is set exactly from version 2.
    pub fn build(mut self) -> GenesisConfig {
        self.validators.sort_by_key(|entry| entry.id);
        let default = match self.application {
            Application::Exchange(_) => PROTOCOL_V4,
            Application::KeyValue => PROTOCOL_V2,
        };
        let protocol_version = self.protocol_version.unwrap_or(default);
        let epoch_length = (protocol_version >= PROTOCOL_V2)
            .then(|| self.epoch_length.unwrap_or(DEFAULT_EPOCH_LENGTH));
        GenesisConfig {
            protocol_version,
            validators: self.validators,
            timing: self.timing,
            limits: self.limits,
            application: self.application,
            epoch_length,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GenesisError {
    UnsupportedVersion(u16),
    InvalidKey {
        index: usize,
        error: KeyError,
    },
    ValidatorSet(ValidatorSetError),
    Timing(TimingError),
    Limits(LimitsError),
    /// Only a version 1 genesis carries an application section.
    ApplicationNeedsVersion1,
    Exchange(ExchangeGenesisError),
    /// An epoch length before version 2, or none from it.
    EpochLengthPresence(u16),
    /// Zero, or not a multiple of [`EPOCH_LENGTH_UNIT`].
    EpochLength(Option<u64>),
    /// Version 3 certifies the exchange's state tree, which the key-value
    /// application does not have (D-203).
    TreeNeedsExchange,
}

impl fmt::Display for GenesisError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedVersion(v) => write!(f, "unsupported protocol version {v}"),
            Self::InvalidKey { index, error } => write!(f, "validator {index}: {error}"),
            Self::ValidatorSet(e) => write!(f, "validator set: {e}"),
            Self::Timing(e) => write!(f, "timing: {e}"),
            Self::Limits(e) => write!(f, "limits: {e}"),
            Self::ApplicationNeedsVersion1 => {
                write!(f, "an application section needs protocol version 1")
            }
            Self::Exchange(e) => write!(f, "{e}"),
            Self::EpochLengthPresence(v) => write!(
                f,
                "an epoch length is set exactly from protocol version 2 (version {v})"
            ),
            Self::EpochLength(length) => write!(
                f,
                "epoch length {} is not a positive multiple of {EPOCH_LENGTH_UNIT}",
                length.unwrap_or(0)
            ),
            Self::TreeNeedsExchange => {
                write!(f, "protocol version 3 needs the exchange application")
            }
        }
    }
}

impl std::error::Error for GenesisError {}

/// A genesis config that passed every check, with everything derived from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidatedGenesis {
    config: GenesisConfig,
    context: ProtocolContext,
    validator_set: ValidatorSet,
    set_hash: Digest,
    genesis_id: BlockId,
}

impl ValidatedGenesis {
    pub fn config(&self) -> &GenesisConfig {
        &self.config
    }

    pub fn context(&self) -> &ProtocolContext {
        &self.context
    }

    pub fn chain_id(&self) -> ChainId {
        self.context.chain_id()
    }

    pub fn validator_set(&self) -> &ValidatorSet {
        &self.validator_set
    }

    pub fn set_hash(&self) -> &Digest {
        &self.set_hash
    }

    pub fn genesis_id(&self) -> BlockId {
        self.genesis_id
    }

    pub fn timing(&self) -> &Timing {
        &self.config.timing
    }

    pub fn limits(&self) -> &ProtocolLimits {
        &self.config.limits
    }

    pub fn application(&self) -> &Application {
        &self.config.application
    }

    /// Blocks per epoch, from version 2.
    pub fn epoch_length(&self) -> Option<u64> {
        self.config.epoch_length
    }

    /// The next set's hash for the boundary claim at `height` (D-152) while
    /// no set change executes (until E6.3): the genesis validators running
    /// the epoch after the one `height` closes. `None` off boundary heights.
    pub fn unchanged_next_set_hash(&self, height: Height) -> Option<Digest> {
        let wire = self.wire();
        let length = wire.epoch_length.filter(|_| wire.is_boundary(height))?;
        let next = EpochNumber::new(height.get() / length);
        Some(entries_hash(&Blake3Hasher, next, &self.config.validators))
    }

    /// The decoding parameters of this chain (D-154).
    pub fn wire(&self) -> Wire {
        let Self { config, .. } = self;
        match config.epoch_length {
            Some(length) => Wire::with_epochs(config.protocol_version, config.limits, length),
            None => Wire::new(config.protocol_version, config.limits),
        }
    }

    pub fn leader(&self, view: Round) -> &Validator {
        leader(&self.validator_set, &self.set_hash, view)
    }

    /// D-104: the D-13 sample for `view` among `eligible` validators (by set
    /// index); `None` if none is eligible.
    pub fn leader_among(&self, view: Round, eligible: &[bool]) -> Option<&Validator> {
        sagittarius_crypto::leader_among(&self.validator_set, &self.set_hash, view, eligible)
    }

    pub fn cert_verifier<'a, V: Verifier>(&'a self, verifier: &'a V) -> CertVerifier<V> {
        CertVerifier::new(self.context, &self.validator_set, self.genesis_id, verifier)
    }

    pub fn block_validator<'a, V: Verifier>(
        &'a self,
        verifier: &'a V,
    ) -> BlockValidator<Blake3Hasher, V> {
        BlockValidator::new(self.cert_verifier(verifier), &Blake3Hasher, self.wire())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sagittarius_crypto::Ed25519Signer;

    fn key(seed: u8) -> PublicKeyBytes {
        Ed25519Signer::from_seed([seed; 32]).public_key()
    }

    /// A version 0 key-value genesis, as recorded before version 2 became
    /// the default.
    fn config() -> GenesisConfig {
        (1..=4)
            .fold(GenesisConfig::builder(), |b, i| {
                b.validator(key(i), u64::from(i))
            })
            .protocol_version(0)
            .build()
    }

    /// D-216 (superseding D-207): new exchange chains are version 4, new
    /// key-value chains version 2, both with 10,000 blocks per epoch,
    /// unless a version is asked for.
    #[test]
    fn the_builder_defaults_to_version_4_for_the_exchange_and_2_otherwise() {
        let validators =
            |b: GenesisBuilder| (1..=4).fold(b, |b, i| b.validator(key(i), u64::from(i)));
        let kv = validators(GenesisConfig::builder()).build();
        let ex = validators(GenesisConfig::builder())
            .exchange(exchange())
            .build();
        for (cfg, version) in [(kv, PROTOCOL_V2), (ex, PROTOCOL_V4)] {
            assert_eq!(cfg.protocol_version, version);
            assert_eq!(cfg.epoch_length, Some(DEFAULT_EPOCH_LENGTH));
            assert!(cfg.validate().is_ok());
        }
        for older in [PROTOCOL_V2, PROTOCOL_V3] {
            let ex = validators(GenesisConfig::builder())
                .exchange(exchange())
                .protocol_version(older)
                .build();
            assert_eq!(ex.protocol_version, older);
            assert!(ex.validate().is_ok());
        }
        let old = validators(GenesisConfig::builder())
            .protocol_version(0)
            .build();
        assert_eq!((old.protocol_version, old.epoch_length), (0, None));
    }

    #[test]
    fn default_config_validates_and_round_trips() {
        let cfg = config();
        let genesis = cfg.validate().unwrap();
        assert_eq!(genesis.validator_set().total_power(), 10);
        assert_eq!(genesis.chain_id(), cfg.chain_id());
        assert_eq!(genesis.context().protocol_version(), 0);
        let bytes = cfg.to_bytes();
        assert_eq!(bytes.len(), 2 + 4 + 4 * 72 + 24 + 16);
        assert_eq!(GenesisConfig::from_bytes(&bytes), Ok(cfg));
    }

    #[test]
    fn builder_order_does_not_change_the_chain() {
        let reversed = (1..=4)
            .rev()
            .fold(GenesisConfig::builder(), |b, i| {
                b.validator(key(i), u64::from(i))
            })
            .protocol_version(0)
            .build();
        assert_eq!(reversed.chain_id(), config().chain_id());
    }

    #[test]
    fn every_field_changes_the_chain_id_and_genesis_block() {
        let base = config();
        let edits: [fn(&mut GenesisConfig); 9] = [
            |c| c.validators[0].voting_power = VotingPower::new(99),
            |c| {
                c.validators.pop();
            },
            |c| c.timing.delta_ms -= 1,
            |c| c.timing.base_ms += 1,
            |c| c.timing.cap_ms += 1,
            |c| c.limits.max_tx_bytes -= 1,
            |c| c.limits.max_block_txs -= 1,
            |c| c.limits.max_payload_bytes -= 1,
            |c| c.limits.max_sync_blocks -= 1,
        ];
        let base_genesis = base.validate().unwrap();
        for (i, edit) in edits.iter().enumerate() {
            let mut changed = base.clone();
            edit(&mut changed);
            let genesis = changed.validate().unwrap();
            assert_ne!(genesis.chain_id(), base_genesis.chain_id(), "edit {i}");
            assert_ne!(genesis.genesis_id(), base_genesis.genesis_id(), "edit {i}");
        }
        let mut version = base.clone();
        version.protocol_version = 1;
        assert_ne!(version.chain_id(), base.chain_id());
    }

    #[test]
    fn rejects_each_class_of_invalid_genesis() {
        let mut version = config();
        version.protocol_version = 6;
        assert_eq!(version.validate(), Err(GenesisError::UnsupportedVersion(6)));
        // D-203: version 3 certifies the exchange's state tree; version 4
        // adds wallet accounts to the exchange (D-212).
        for v in [PROTOCOL_V3, PROTOCOL_V4] {
            let mut key_value = config();
            key_value.protocol_version = v;
            key_value.epoch_length = Some(1_000);
            assert_eq!(key_value.validate(), Err(GenesisError::TreeNeedsExchange));
        }
        let v4 = (1..=4)
            .fold(GenesisConfig::builder(), |b, i| {
                b.validator(key(i), u64::from(i))
            })
            .exchange(exchange())
            .protocol_version(PROTOCOL_V4)
            .epoch_length(1_000)
            .build();
        assert!(v4.validate().unwrap().context().is_v4());
        let v3 = (1..=4)
            .fold(GenesisConfig::builder(), |b, i| {
                b.validator(key(i), u64::from(i))
            })
            .exchange(exchange())
            .protocol_version(PROTOCOL_V3)
            .epoch_length(1_000)
            .build();
        let accepted = v3.validate().unwrap();
        assert!(accepted.context().is_v3());
        assert_eq!(GenesisConfig::from_bytes(&v3.to_bytes()), Ok(v3));

        let mut identity = [0u8; 32];
        identity[0] = 1;
        let weak = GenesisConfig::builder()
            .validator(PublicKeyBytes::new(identity), 1)
            .build();
        assert_eq!(
            weak.validate(),
            Err(GenesisError::InvalidKey {
                index: 0,
                error: KeyError::Weak
            })
        );

        // D-142: y = 3 encoded as 3 + p, a point of large order.
        let mut non_canonical = [0xff; 32];
        non_canonical[0] = 0xf0;
        non_canonical[31] = 0x7f;
        let duplicate_point = GenesisConfig::builder()
            .validator(PublicKeyBytes::new(non_canonical), 1)
            .build();
        assert_eq!(
            duplicate_point.validate(),
            Err(GenesisError::InvalidKey {
                index: 0,
                error: KeyError::NonCanonical
            })
        );

        assert_eq!(
            GenesisConfig::builder().build().validate(),
            Err(GenesisError::ValidatorSet(ValidatorSetError::Empty))
        );
        let mut unsorted = config();
        unsorted.validators.swap(0, 1);
        assert!(matches!(
            unsorted.validate(),
            Err(GenesisError::ValidatorSet(
                ValidatorSetError::NotCanonicalOrder { .. }
            ))
        ));
        let mut zero = config();
        zero.validators[2].voting_power = VotingPower::ZERO;
        assert_eq!(
            zero.validate(),
            Err(GenesisError::ValidatorSet(ValidatorSetError::ZeroPower {
                index: 2
            }))
        );
        let mut forged_id = config();
        forged_id.validators[0].public_key = key(9);
        assert!(matches!(
            forged_id.validate(),
            Err(GenesisError::ValidatorSet(ValidatorSetError::IdMismatch {
                index: 0
            }))
        ));

        let mut timing = config();
        timing.timing.base_ms = 4 * timing.timing.delta_ms - 1;
        assert!(matches!(
            timing.validate(),
            Err(GenesisError::Timing(TimingError::BaseBelowFourDelta { .. }))
        ));
        timing.timing.base_ms += 1;
        assert!(timing.validate().is_ok());

        let mut limits = config();
        limits.limits.max_sync_blocks = 0;
        assert_eq!(
            limits.validate(),
            Err(GenesisError::Limits(LimitsError::Zero {
                field: "max_sync_blocks"
            }))
        );
    }

    fn exchange() -> ExchangeGenesis {
        use sagittarius_orderbook::{Asset, AssetId, GenesisBalance, Market, MarketId};
        let account = |n: u8| sagittarius_types::AccountId::new(Digest::new([n; 32]));
        ExchangeGenesis {
            assets: vec![
                Asset {
                    id: AssetId(0),
                    symbol: b"BTC".to_vec(),
                    decimals: 8,
                },
                Asset {
                    id: AssetId(1),
                    symbol: b"USDC".to_vec(),
                    decimals: 6,
                },
            ],
            markets: vec![Market {
                id: MarketId(0),
                base: AssetId(0),
                quote: AssetId(1),
                lot_size: 10_000,
                tick_value: 1,
                min_lots: 1,
                maker_fee_bps: 10,
                taker_fee_bps: 20,
            }],
            balances: vec![GenesisBalance {
                account: account(1),
                asset: AssetId(1),
                amount: 5,
            }],
            fee_account: account(9),
            faucet: Some(key(7)),
            bonding: None,
        }
    }

    fn exchange_config() -> GenesisConfig {
        (1..=4)
            .fold(GenesisConfig::builder(), |b, i| {
                b.validator(key(i), u64::from(i))
            })
            .exchange(exchange())
            .protocol_version(1)
            .build()
    }

    #[test]
    fn an_exchange_genesis_is_version_1_and_round_trips() {
        let cfg = exchange_config();
        assert_eq!(cfg.protocol_version, 1);
        let genesis = cfg.validate().unwrap();
        assert_eq!(genesis.context().protocol_version(), 1);
        assert_eq!(genesis.application(), &Application::Exchange(exchange()));
        let bytes = cfg.to_bytes();
        assert_eq!(GenesisConfig::from_bytes(&bytes), Ok(cfg.clone()));
        assert_ne!(cfg.chain_id(), config().chain_id());
        // The application is part of the chain.
        let mut other = cfg.clone();
        if let Application::Exchange(e) = &mut other.application {
            e.balances[0].amount += 1;
        }
        assert_ne!(other.chain_id(), cfg.chain_id());
        // Version 1 also carries the key-value application, tagged 0.
        let mut kv = config();
        kv.protocol_version = 1;
        let bytes = kv.to_bytes();
        assert_eq!(bytes.last(), Some(&0));
        assert_eq!(GenesisConfig::from_bytes(&bytes), Ok(kv.clone()));
        assert!(kv.validate().is_ok());
        let mut bad_tag = bytes;
        *bad_tag.last_mut().unwrap() = 2;
        assert!(GenesisConfig::from_bytes(&bad_tag).is_err());
    }

    #[test]
    fn a_version_2_genesis_carries_the_epoch_length() {
        let cfg = (1..=4)
            .fold(GenesisConfig::builder(), |b, i| {
                b.validator(key(i), u64::from(i))
            })
            .protocol_version(2)
            .build();
        assert_eq!(cfg.epoch_length, Some(DEFAULT_EPOCH_LENGTH));
        let genesis = cfg.validate().unwrap();
        assert_eq!(genesis.epoch_length(), Some(10_000));
        assert_eq!(genesis.wire().epoch_length, Some(10_000));
        let bytes = cfg.to_bytes();
        // Version 1's bytes, then the epoch length.
        assert_eq!(bytes.len(), 2 + 4 + 4 * 72 + 24 + 16 + 1 + 8);
        assert_eq!(bytes[bytes.len() - 8..], 10_000u64.to_be_bytes());
        assert_eq!(GenesisConfig::from_bytes(&bytes), Ok(cfg.clone()));
        let mut other = cfg.clone();
        other.epoch_length = Some(2_000);
        assert_ne!(other.chain_id(), cfg.chain_id());
        assert_ne!(other.validate().unwrap().genesis_id(), genesis.genesis_id());
        // The genesis block of a version 2 chain has timestamp 0.
        let header = sagittarius_types::genesis_header(&Blake3Hasher, genesis.context());
        assert_eq!(header.timestamp, Some(sagittarius_types::Millis::ZERO));
        assert_eq!(
            header.id(&Blake3Hasher, genesis.context()),
            genesis.genesis_id()
        );

        for length in [0, 999, 1_500] {
            let mut bad = cfg.clone();
            bad.epoch_length = Some(length);
            assert_eq!(bad.validate(), Err(GenesisError::EpochLength(Some(length))));
        }
        let mut missing = cfg.clone();
        missing.epoch_length = None;
        assert_eq!(
            missing.validate(),
            Err(GenesisError::EpochLengthPresence(2))
        );
        let mut early = config();
        early.epoch_length = Some(1_000);
        assert_eq!(early.validate(), Err(GenesisError::EpochLengthPresence(0)));
    }

    #[test]
    fn boundary_claims_name_the_unchanged_set_for_the_next_epoch() {
        let cfg = (1..=4)
            .fold(GenesisConfig::builder(), |b, i| {
                b.validator(key(i), u64::from(i))
            })
            .protocol_version(2)
            .epoch_length(1_000)
            .build();
        let genesis = cfg.validate().unwrap();
        assert_eq!(genesis.unchanged_next_set_hash(Height::new(990)), None);
        let next = |epoch| {
            let set = ValidatorSet::try_new(
                EpochNumber::new(epoch),
                cfg.validators.clone(),
                &Blake3IdScheme,
            )
            .unwrap();
            validator_set_hash(&set)
        };
        assert_eq!(
            genesis.unchanged_next_set_hash(Height::new(1_000)),
            Some(next(1))
        );
        assert_eq!(
            genesis.unchanged_next_set_hash(Height::new(3_000)),
            Some(next(3))
        );
        assert_ne!(next(1), *genesis.set_hash());
        // Before version 2 there are no boundaries.
        assert_eq!(
            config()
                .validate()
                .unwrap()
                .unchanged_next_set_hash(Height::new(1_000)),
            None
        );
    }

    #[test]
    fn an_exchange_needs_version_1_and_a_valid_exchange() {
        let mut v0 = exchange_config();
        v0.protocol_version = 0;
        assert_eq!(v0.validate(), Err(GenesisError::ApplicationNeedsVersion1));
        let mut bad = exchange_config();
        if let Application::Exchange(e) = &mut bad.application {
            e.markets[0].quote = sagittarius_orderbook::AssetId(0);
        }
        assert!(matches!(bad.validate(), Err(GenesisError::Exchange(_))));
        let mut unordered = exchange_config();
        if let Application::Exchange(e) = &mut unordered.application {
            e.balances.push(e.balances[0]);
        }
        assert!(matches!(
            unordered.validate(),
            Err(GenesisError::Exchange(_))
        ));
    }

    #[test]
    fn decoding_rejects_oversized_validator_lists() {
        let mut bytes = Vec::new();
        PROTOCOL_VERSION.encode(&mut bytes);
        129u32.encode(&mut bytes);
        assert_eq!(
            GenesisConfig::from_bytes(&bytes),
            Err(DecodeError::LengthLimit { len: 129, max: 128 })
        );
        let mut trailing = config().to_bytes();
        trailing.push(0);
        assert_eq!(
            GenesisConfig::from_bytes(&trailing),
            Err(DecodeError::TrailingBytes { remaining: 1 })
        );
    }
}
