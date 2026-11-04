use std::fmt;

use sagittarius_crypto::{
    Blake3Hasher, Blake3IdScheme, KeyError, digest, leader, validate_public_key, validator_set_hash,
};
use sagittarius_types::{
    BlockId, BlockValidator, CertVerifier, ChainId, Decode, DecodeError, DecodeLimits, Digest,
    Domain, Encode, EpochNumber, LimitsError, MAX_VALIDATORS, PROTOCOL_VERSION, ProtocolContext,
    ProtocolLimits, PublicKeyBytes, Reader, Round, Timing, TimingError, Validator, ValidatorEntry,
    ValidatorIdScheme, ValidatorSet, ValidatorSetError, Verifier, VotingPower, decode_exact,
    genesis_id,
};

/// `protocol_version ‖ validators ‖ timing ‖ limits`; see `docs/protocol.md`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GenesisConfig {
    pub protocol_version: u16,
    /// Epoch-zero validators, in ascending ID order.
    pub validators: Vec<ValidatorEntry>,
    pub timing: Timing,
    pub limits: ProtocolLimits,
}

impl GenesisConfig {
    pub fn builder() -> GenesisBuilder {
        GenesisBuilder::default()
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        self.to_canonical_bytes()
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, DecodeError> {
        let max_validators = u32::try_from(MAX_VALIDATORS).unwrap_or(u32::MAX);
        decode_exact(bytes, DecodeLimits::new(0, max_validators))
    }

    /// `BLAKE3(ProtocolConfig domain, canonical bytes)`, computed whether or
    /// not the config is valid.
    pub fn chain_id(&self) -> ChainId {
        ChainId::new(digest(Domain::ProtocolConfig, &self.to_bytes()))
    }

    pub fn validate(&self) -> Result<ValidatedGenesis, GenesisError> {
        if self.protocol_version != PROTOCOL_VERSION {
            return Err(GenesisError::UnsupportedVersion(self.protocol_version));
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
    fn encode(&self, out: &mut Vec<u8>) {
        self.protocol_version.encode(out);
        self.validators.encode(out);
        self.timing.encode(out);
        self.limits.encode(out);
    }
}

impl Decode for GenesisConfig {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            protocol_version: u16::decode(reader)?,
            validators: Vec::decode(reader)?,
            timing: Timing::decode(reader)?,
            limits: ProtocolLimits::decode(reader)?,
        })
    }
}

/// Builds a canonical config: derives each validator ID from its key and sorts.
#[derive(Clone, Debug, Default)]
pub struct GenesisBuilder {
    validators: Vec<ValidatorEntry>,
    timing: Timing,
    limits: ProtocolLimits,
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

    pub fn build(mut self) -> GenesisConfig {
        self.validators.sort_by_key(|entry| entry.id);
        GenesisConfig {
            protocol_version: PROTOCOL_VERSION,
            validators: self.validators,
            timing: self.timing,
            limits: self.limits,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GenesisError {
    UnsupportedVersion(u16),
    InvalidKey { index: usize, error: KeyError },
    ValidatorSet(ValidatorSetError),
    Timing(TimingError),
    Limits(LimitsError),
}

impl fmt::Display for GenesisError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedVersion(v) => write!(f, "unsupported protocol version {v}"),
            Self::InvalidKey { index, error } => write!(f, "validator {index}: {error}"),
            Self::ValidatorSet(e) => write!(f, "validator set: {e}"),
            Self::Timing(e) => write!(f, "timing: {e}"),
            Self::Limits(e) => write!(f, "limits: {e}"),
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

    pub fn leader(&self, view: Round) -> &Validator {
        leader(&self.validator_set, &self.set_hash, view)
    }

    /// D-104: the D-13 sample for `view` among `eligible` validators (by set
    /// index); `None` if none is eligible.
    pub fn leader_among(&self, view: Round, eligible: &[bool]) -> Option<&Validator> {
        sagittarius_crypto::leader_among(&self.validator_set, &self.set_hash, view, eligible)
    }

    pub fn cert_verifier<'a, V: Verifier>(&'a self, verifier: &'a V) -> CertVerifier<'a, V> {
        CertVerifier::new(self.context, &self.validator_set, self.genesis_id, verifier)
    }

    pub fn block_validator<'a, V: Verifier>(
        &'a self,
        verifier: &'a V,
    ) -> BlockValidator<'a, Blake3Hasher, V> {
        BlockValidator::new(
            self.cert_verifier(verifier),
            &Blake3Hasher,
            self.config.limits,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sagittarius_crypto::Ed25519Signer;

    fn key(seed: u8) -> PublicKeyBytes {
        Ed25519Signer::from_seed([seed; 32]).public_key()
    }

    fn config() -> GenesisConfig {
        (1..=4)
            .fold(GenesisConfig::builder(), |b, i| {
                b.validator(key(i), u64::from(i))
            })
            .build()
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
        version.protocol_version = 1;
        assert_eq!(version.validate(), Err(GenesisError::UnsupportedVersion(1)));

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
