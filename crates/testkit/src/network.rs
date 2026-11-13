use sagittarius_config::{Application, GenesisConfig, ValidatedGenesis};
use sagittarius_crypto::{Blake3Hasher, Ed25519Signer, Ed25519Verifier};
use sagittarius_types::{
    Block, BlockHeader, BlockId, BlockValidator, CertVerifier, CertificateProof, CommitProof,
    EpochNumber, Millis, PROTOCOL_V2, ParentCertificate, ParentRef, Payload, Proposal,
    ProtocolContext, ProtocolLimits, QuorumCertificate, Round, SignerBitmap, Statement, Timeout,
    TimeoutCertificate, TimeoutStatement, Timing, ValidatedBlock, ValidatorId, ValidatorSet, Vote,
    VoteStatement, Wire,
};

/// The signing key with seed `[seed; 32]`.
pub fn signer(seed: u8) -> Ed25519Signer {
    Ed25519Signer::from_seed([seed; 32])
}

/// A validated genesis whose validator `i` (in input order) has key
/// `signer(i + 1)`, with fixture builders for signed consensus data.
///
/// Indices in this API are canonical indices: positions in the validator set,
/// which is sorted by ID and is the signer bitmap order.
pub struct TestNetwork {
    genesis: ValidatedGenesis,
    /// `signers[i]` holds the key of canonical index `i`.
    signers: Vec<Ed25519Signer>,
    /// `key_seeds[i]` is the seed of `signers[i]`.
    key_seeds: Vec<u8>,
}

impl TestNetwork {
    /// # Panics
    ///
    /// Panics if the powers do not form a valid set (empty, zero power, or
    /// more than 128 validators).
    pub fn new(powers: &[u64]) -> Self {
        Self::with_params(powers, Timing::DEFAULT, ProtocolLimits::DEFAULT)
    }

    /// # Panics
    ///
    /// Panics if the resulting genesis is invalid.
    pub fn with_params(powers: &[u64], timing: Timing, limits: ProtocolLimits) -> Self {
        Self::with_application(powers, timing, limits, Application::KeyValue)
    }

    /// Like [`TestNetwork::with_params`], running `application` (D-123):
    /// the exchange makes it a protocol version 1 genesis.
    ///
    /// # Panics
    ///
    /// Panics if the resulting genesis is invalid.
    pub fn with_application(
        powers: &[u64],
        timing: Timing,
        limits: ProtocolLimits,
        application: Application,
    ) -> Self {
        Self::with_version(powers, timing, limits, application, None)
    }

    /// A protocol version 2 key-value network (D-154) with epoch length
    /// 1,000 (D-150): block timestamps and tagged payload entries.
    ///
    /// # Panics
    ///
    /// Panics if the resulting genesis is invalid.
    pub fn v2(powers: &[u64]) -> Self {
        Self::with_version(
            powers,
            Timing::DEFAULT,
            ProtocolLimits::DEFAULT,
            Application::KeyValue,
            Some(PROTOCOL_V2),
        )
    }

    /// Like [`TestNetwork::with_application`] at `version` (the builder's
    /// default if `None`); version 2 gets epoch length 1,000.
    ///
    /// # Panics
    ///
    /// Panics if the resulting genesis is invalid.
    pub fn with_version(
        powers: &[u64],
        timing: Timing,
        limits: ProtocolLimits,
        application: Application,
        version: Option<u16>,
    ) -> Self {
        let seeds: Vec<u8> = (1..=powers.len())
            .map(|i| u8::try_from(i).expect("at most 255 test validators"))
            .collect();
        let config = powers
            .iter()
            .zip(&seeds)
            .fold(GenesisConfig::builder(), |b, (&power, &seed)| {
                b.validator(signer(seed).public_key(), power)
            })
            .timing(timing)
            .limits(limits);
        let config = match application {
            Application::KeyValue => config,
            Application::Exchange(exchange) => config.exchange(exchange),
        };
        let config = match version {
            Some(version) => config.protocol_version(version).epoch_length(1_000),
            None => config,
        }
        .build();
        let genesis = config.validate().expect("test genesis is valid");
        let key_seeds: Vec<u8> = genesis
            .validator_set()
            .validators()
            .iter()
            .map(|v| {
                seeds
                    .iter()
                    .copied()
                    .find(|&s| signer(s).public_key() == *v.public_key())
                    .expect("every validator has a test seed")
            })
            .collect();
        let signers = key_seeds.iter().map(|&s| signer(s)).collect();
        Self {
            genesis,
            signers,
            key_seeds,
        }
    }

    pub fn genesis(&self) -> &ValidatedGenesis {
        &self.genesis
    }

    pub fn context(&self) -> &ProtocolContext {
        self.genesis.context()
    }

    /// The decoding parameters of this network's chain.
    pub fn wire(&self) -> Wire {
        self.genesis.wire()
    }

    pub fn set(&self) -> &ValidatorSet {
        self.genesis.validator_set()
    }

    pub fn len(&self) -> usize {
        self.signers.len()
    }

    pub fn is_empty(&self) -> bool {
        self.signers.is_empty()
    }

    /// A new, owned copy of validator `index`'s signing key, for a node
    /// runtime that keeps its own.
    pub fn owned_signer(&self, index: usize) -> Ed25519Signer {
        signer(self.key_seeds[index])
    }

    pub fn signer(&self, index: usize) -> &Ed25519Signer {
        &self.signers[index]
    }

    pub fn id(&self, index: usize) -> ValidatorId {
        self.set().validators()[index].id()
    }

    pub fn power(&self, index: usize) -> u64 {
        self.set().validators()[index].voting_power().get()
    }

    /// Canonical index of `leader(view)`.
    ///
    /// # Panics
    ///
    /// Never: the leader is a member of the set.
    pub fn leader_index(&self, view: Round) -> usize {
        let id = self.genesis.leader(view).id();
        self.set().index_of(&id).expect("leader is a member")
    }

    pub fn genesis_parent(&self) -> ParentRef {
        ParentRef::genesis(self.genesis.genesis_id())
    }

    pub fn cert_verifier(&self) -> CertVerifier<'_, Ed25519Verifier> {
        self.genesis.cert_verifier(&Ed25519Verifier)
    }

    pub fn block_validator(&self) -> BlockValidator<'_, Blake3Hasher, Ed25519Verifier> {
        self.genesis.block_validator(&Ed25519Verifier)
    }

    pub fn vote_statement(&self, view: Round, block_id: BlockId) -> VoteStatement {
        VoteStatement {
            context: *self.context(),
            epoch: EpochNumber::ZERO,
            view,
            block_id,
        }
    }

    pub fn timeout_statement(&self, view: Round) -> TimeoutStatement {
        TimeoutStatement {
            context: *self.context(),
            epoch: EpochNumber::ZERO,
            view,
        }
    }

    pub fn vote(&self, index: usize, view: Round, block_id: BlockId) -> Vote {
        Vote {
            epoch: EpochNumber::ZERO,
            view,
            block_id,
            voter: self.id(index),
            signature: self
                .vote_statement(view, block_id)
                .sign_with(self.signer(index)),
        }
    }

    pub fn timeout(&self, index: usize, view: Round) -> Timeout {
        Timeout {
            epoch: EpochNumber::ZERO,
            view,
            sender: self.id(index),
            signature: self.timeout_statement(view).sign_with(self.signer(index)),
        }
    }

    /// A QC signed by `signers`, which need not reach quorum.
    ///
    /// # Panics
    ///
    /// Panics on an index outside the set or a repeated index.
    pub fn qc(
        &self,
        view: Round,
        block_id: BlockId,
        signers: impl IntoIterator<Item = usize>,
    ) -> QuorumCertificate {
        let (signers, proof) = self.sign_all(&self.vote_statement(view, block_id), signers);
        QuorumCertificate {
            epoch: EpochNumber::ZERO,
            view,
            block_id,
            signers,
            proof,
        }
    }

    pub fn full_qc(&self, view: Round, block_id: BlockId) -> QuorumCertificate {
        self.qc(view, block_id, 0..self.len())
    }

    /// A TC signed by `signers`, which need not reach quorum.
    ///
    /// # Panics
    ///
    /// Panics on an index outside the set or a repeated index.
    pub fn tc(&self, view: Round, signers: impl IntoIterator<Item = usize>) -> TimeoutCertificate {
        let (signers, proof) = self.sign_all(&self.timeout_statement(view), signers);
        TimeoutCertificate {
            epoch: EpochNumber::ZERO,
            view,
            signers,
            proof,
        }
    }

    pub fn full_tc(&self, view: Round) -> TimeoutCertificate {
        self.tc(view, 0..self.len())
    }

    fn sign_all(
        &self,
        statement: &impl Statement,
        signers: impl IntoIterator<Item = usize>,
    ) -> (SignerBitmap, CertificateProof) {
        let bitmap = SignerBitmap::from_indices(signers, self.len()).expect("valid signer indices");
        let signatures = bitmap
            .iter()
            .map(|i| statement.sign_with(self.signer(i)))
            .collect();
        (bitmap, CertificateProof::Individual(signatures))
    }

    /// A child of `parent` proposed by `leader(round)`.
    ///
    /// # Panics
    ///
    /// Panics if `parent` is at the maximum height.
    pub fn block(
        &self,
        parent: &ParentRef,
        justify: ParentCertificate,
        round: Round,
        payload: Payload,
    ) -> Block {
        let timestamp = Millis::new(parent.timestamp.get() + 1);
        self.block_at(parent, justify, round, payload, timestamp)
    }

    /// [`TestNetwork::block`] with the proposer's `timestamp` (D-138), which
    /// the header carries from version 2 only.
    ///
    /// # Panics
    ///
    /// Panics if `parent` is at the maximum height.
    pub fn block_at(
        &self,
        parent: &ParentRef,
        justify: ParentCertificate,
        round: Round,
        payload: Payload,
        timestamp: Millis,
    ) -> Block {
        Block {
            header: BlockHeader {
                parent_id: parent.id,
                height: parent.height.checked_next().expect("height below maximum"),
                round,
                epoch: EpochNumber::ZERO,
                timestamp: self.context().is_v2().then_some(timestamp),
                proposer: self.id(self.leader_index(round)),
                payload_hash: payload.hash(&Blake3Hasher),
                justify,
            },
            payload,
        }
    }

    /// `block` signed by its proposer's key.
    ///
    /// # Panics
    ///
    /// Panics if the proposer is not in the set.
    pub fn proposal(&self, block: Block, entry_tc: Option<TimeoutCertificate>) -> Proposal {
        let index = self
            .set()
            .index_of(&block.header.proposer)
            .expect("proposer is a member");
        Proposal::sign(
            block,
            entry_tc,
            self.signer(index),
            &Blake3Hasher,
            self.context(),
        )
    }

    /// A happy-path chain of `len` blocks at rounds 1, 2, ..., each justified
    /// by a full QC for its parent, with one payload entry per block.
    ///
    /// # Panics
    ///
    /// Never for `len` below `u64::MAX`.
    pub fn chain(&self, len: u64) -> Vec<ValidatedBlock> {
        self.chain_of((1..=len).map(|round| vec![round.to_be_bytes().to_vec()]))
    }

    /// The C1 proof that `chain[tip]` is final: its full QC, its child
    /// `chain[tip + 1]`, and the child's full QC.
    ///
    /// # Panics
    ///
    /// If `chain[tip + 1]` does not exist.
    pub fn commit_proof(&self, chain: &[ValidatedBlock], tip: usize) -> CommitProof {
        let certs = self.cert_verifier();
        let qc = |b: &ValidatedBlock| {
            certs
                .verify_qc(&self.full_qc(b.round(), b.id()))
                .expect("full QC verifies")
        };
        CommitProof {
            tip_qc: qc(&chain[tip]),
            child: chain[tip + 1].clone(),
            child_qc: qc(&chain[tip + 1]),
        }
    }

    /// Like [`TestNetwork::chain`], with the given payload entries per block.
    ///
    /// # Panics
    ///
    /// If a payload exceeds the genesis limits.
    pub fn chain_of(
        &self,
        payloads: impl IntoIterator<Item = Vec<Vec<u8>>>,
    ) -> Vec<ValidatedBlock> {
        let validator = self.block_validator();
        let mut parent = self.genesis_parent();
        let mut justify = ParentCertificate::Genesis;
        let mut blocks = Vec::new();
        for (round, entries) in (1..).zip(payloads) {
            let payload = Payload::new(entries);
            let block = self.block(&parent, justify, Round::new(round), payload);
            let block = validator
                .validate_block(block, &parent)
                .expect("fixture chain is valid");
            parent = block.as_parent();
            justify = ParentCertificate::Quorum(self.full_qc(block.round(), block.id()));
            blocks.push(block);
        }
        blocks
    }
}
