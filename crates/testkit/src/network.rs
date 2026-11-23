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
    /// Keys outside the genesis set, for followers and joining validators
    /// (D-153): indices `len()..members()`, seeds from [`EXTRA_SEED`].
    extra: Vec<Ed25519Signer>,
}

/// The seed of the first key outside the genesis set.
pub const EXTRA_SEED: u8 = 200;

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

    /// Like [`TestNetwork::with_application`] at `version` (if `None`,
    /// version 0 for the key-value application and 1 for the exchange, as
    /// the fixtures were recorded); version 2 gets epoch length 1,000.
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
        let application_version: u16 = match application {
            Application::KeyValue => 0,
            Application::Exchange(_) => 1,
        };
        let config = match application {
            Application::KeyValue => config,
            Application::Exchange(exchange) => config.exchange(exchange),
        };
        // The fixtures keep their versions (D-158, D-174): version 0 for the
        // key-value application and 1 for the exchange unless asked.
        let config = match (version, &application_version) {
            (Some(version), _) => config.protocol_version(version).epoch_length(1_000),
            (None, pinned) => config.protocol_version(*pinned),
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
            extra: Vec::new(),
        }
    }

    /// The same network with `count` more keys outside the genesis set, at
    /// member indices `len()..len() + count` (D-153).
    ///
    /// # Panics
    ///
    /// Beyond 55 extra keys.
    #[must_use]
    pub fn with_extra(mut self, count: usize) -> Self {
        self.extra = (0..count)
            .map(|i| signer(EXTRA_SEED + u8::try_from(i).expect("at most 55 extra keys")))
            .collect();
        self
    }

    /// Every key this network knows: the genesis set's, then the extra ones.
    pub fn members(&self) -> usize {
        self.signers.len() + self.extra.len()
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

    /// Member `index`'s key: a genesis validator's below `len()`, else an
    /// extra one.
    pub fn signer(&self, index: usize) -> &Ed25519Signer {
        match index.checked_sub(self.signers.len()) {
            None => &self.signers[index],
            Some(extra) => &self.extra[extra],
        }
    }

    pub fn id(&self, index: usize) -> ValidatorId {
        if index < self.signers.len() {
            self.set().validators()[index].id()
        } else {
            sagittarius_types::ValidatorIdScheme::validator_id(
                &sagittarius_crypto::Blake3IdScheme,
                &self.signer(index).public_key(),
            )
        }
    }

    /// Member `index`'s genesis power, 0 outside the genesis set.
    pub fn power(&self, index: usize) -> u64 {
        self.set()
            .validators()
            .get(index)
            .map_or(0, |v| v.voting_power().get())
    }

    /// The member index of `id`, among genesis and extra keys.
    pub fn member_of(&self, id: &ValidatorId) -> Option<usize> {
        self.set()
            .index_of(id)
            .or_else(|| (self.signers.len()..self.members()).find(|&i| self.id(i) == *id))
    }

    /// The entry of member `index` at `power`.
    pub fn entry(&self, index: usize, power: u64) -> sagittarius_types::ValidatorEntry {
        sagittarius_types::ValidatorEntry {
            id: self.id(index),
            public_key: self.signer(index).public_key(),
            voting_power: sagittarius_types::VotingPower::new(power),
        }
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

    pub fn cert_verifier(&self) -> CertVerifier<Ed25519Verifier> {
        self.genesis.cert_verifier(&Ed25519Verifier)
    }

    pub fn block_validator(&self) -> BlockValidator<Blake3Hasher, Ed25519Verifier> {
        self.genesis.block_validator(&Ed25519Verifier)
    }

    pub fn vote_statement(&self, view: Round, block_id: BlockId) -> VoteStatement {
        self.vote_statement_in(EpochNumber::ZERO, view, block_id)
    }

    /// Epoch `epoch`'s vote statement; the same validators sign every epoch
    /// of a test network (D-165).
    pub fn vote_statement_in(
        &self,
        epoch: EpochNumber,
        view: Round,
        block_id: BlockId,
    ) -> VoteStatement {
        VoteStatement {
            context: *self.context(),
            epoch,
            view,
            block_id,
        }
    }

    pub fn timeout_statement(&self, view: Round) -> TimeoutStatement {
        self.timeout_statement_in(EpochNumber::ZERO, view)
    }

    pub fn timeout_statement_in(&self, epoch: EpochNumber, view: Round) -> TimeoutStatement {
        TimeoutStatement {
            context: *self.context(),
            epoch,
            view,
        }
    }

    pub fn vote(&self, index: usize, view: Round, block_id: BlockId) -> Vote {
        self.vote_in(EpochNumber::ZERO, index, view, block_id)
    }

    pub fn vote_in(
        &self,
        epoch: EpochNumber,
        index: usize,
        view: Round,
        block_id: BlockId,
    ) -> Vote {
        Vote {
            epoch,
            view,
            block_id,
            voter: self.id(index),
            signature: self
                .vote_statement_in(epoch, view, block_id)
                .sign_with(self.signer(index)),
        }
    }

    pub fn timeout(&self, index: usize, view: Round) -> Timeout {
        self.timeout_in(EpochNumber::ZERO, index, view)
    }

    pub fn timeout_in(&self, epoch: EpochNumber, index: usize, view: Round) -> Timeout {
        Timeout {
            epoch,
            view,
            sender: self.id(index),
            signature: self
                .timeout_statement_in(epoch, view)
                .sign_with(self.signer(index)),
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
        self.qc_in(EpochNumber::ZERO, view, block_id, signers)
    }

    /// [`TestNetwork::qc`] in epoch `epoch`.
    ///
    /// # Panics
    ///
    /// Panics on an index outside the set or a repeated index.
    pub fn qc_in(
        &self,
        epoch: EpochNumber,
        view: Round,
        block_id: BlockId,
        signers: impl IntoIterator<Item = usize>,
    ) -> QuorumCertificate {
        let (signers, proof) =
            self.sign_all(&self.vote_statement_in(epoch, view, block_id), signers);
        QuorumCertificate {
            epoch,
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
        self.tc_in(EpochNumber::ZERO, view, signers)
    }

    /// [`TestNetwork::tc`] in epoch `epoch`.
    ///
    /// # Panics
    ///
    /// Panics on an index outside the set or a repeated index.
    pub fn tc_in(
        &self,
        epoch: EpochNumber,
        view: Round,
        signers: impl IntoIterator<Item = usize>,
    ) -> TimeoutCertificate {
        let (signers, proof) = self.sign_all(&self.timeout_statement_in(epoch, view), signers);
        TimeoutCertificate {
            epoch,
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
            bridge: Vec::new(),
        }
    }

    /// The genesis validators as epoch `epoch`'s set (no set change).
    ///
    /// # Panics
    ///
    /// Never: the genesis set is valid.
    pub fn set_in(&self, epoch: EpochNumber) -> ValidatorSet {
        let entries = self
            .set()
            .validators()
            .iter()
            .map(|v| sagittarius_types::ValidatorEntry {
                id: v.id(),
                public_key: *v.public_key(),
                voting_power: v.voting_power(),
            })
            .collect();
        ValidatorSet::try_new(epoch, entries, &sagittarius_crypto::Blake3IdScheme)
            .expect("the genesis set is valid in any epoch")
    }

    /// The payload entry (kind `0x01`) of a set change to `validators` for
    /// epoch `epoch + 1`, signed by every validator over epoch `epoch`'s
    /// statement (D-149); the genesis validators sign every epoch here.
    ///
    /// # Panics
    ///
    /// Never for a set of at most 128 validators.
    pub fn set_change_entry(
        &self,
        epoch: EpochNumber,
        mut validators: Vec<sagittarius_types::ValidatorEntry>,
    ) -> Vec<u8> {
        validators.sort_by_key(|e| e.id);
        let unsigned = sagittarius_types::SetChange {
            next_epoch: EpochNumber::new(epoch.get() + 1),
            validators,
            signers: SignerBitmap::from_indices(0..self.len(), self.len())
                .expect("every validator signs"),
            signatures: Vec::new(),
        };
        let statement = unsigned.statement(*self.context(), epoch, &Blake3Hasher);
        let change = sagittarius_types::SetChange {
            signatures: (0..self.len())
                .map(|i| statement.sign_with(self.signer(i)))
                .collect(),
            ..unsigned
        };
        let mut out = vec![sagittarius_types::ENTRY_SET_CHANGE];
        sagittarius_types::Encode::encode(&change, &mut out);
        out
    }

    /// The set's entries, with powers.
    pub fn entries(&self) -> Vec<sagittarius_types::ValidatorEntry> {
        self.set()
            .validators()
            .iter()
            .map(|v| sagittarius_types::ValidatorEntry {
                id: v.id(),
                public_key: *v.public_key(),
                voting_power: v.voting_power(),
            })
            .collect()
    }

    /// The block validator of epoch `epoch`, rooted at `root` (D-165,
    /// D-166), with the genesis validators.
    pub fn validator_in(
        &self,
        epoch: EpochNumber,
        root: BlockId,
    ) -> BlockValidator<Blake3Hasher, Ed25519Verifier> {
        self.block_validator().for_epoch(&self.set_in(epoch), root)
    }

    /// A happy-path version 2 chain of `len` blocks across epochs with no set
    /// change: each epoch's blocks at rounds 1, 2, ..., the first justified
    /// by `EpochStart` on the closing block of the epoch before (D-166).
    ///
    /// # Panics
    ///
    /// On a network without epochs.
    pub fn epoch_chain(&self, len: u64) -> Vec<ValidatedBlock> {
        let length = self.genesis.epoch_length().expect("a version 2 network");
        let mut parent = self.genesis_parent();
        let mut justify = ParentCertificate::Genesis;
        let mut validator = self.block_validator();
        let mut blocks: Vec<ValidatedBlock> = Vec::new();
        let mut round = 0;
        for height in 1..=len {
            let epoch = EpochNumber::new((height - 1) / length);
            if epoch != validator.certs().set().epoch() {
                validator = self.validator_in(epoch, parent.id);
                justify = ParentCertificate::EpochStart(epoch);
                // The root ranks as view 0 in the epoch it begins.
                parent.round = Round::ZERO;
                round = 0;
            }
            round += 1;
            let payload = Payload::new(vec![height.to_be_bytes().to_vec()]);
            let mut block = self.block(&parent, justify, Round::new(round), payload);
            block.header.epoch = epoch;
            let block = validator
                .validate_block(block, &parent)
                .expect("fixture chain is valid");
            parent = block.as_parent();
            justify = ParentCertificate::Quorum(self.qc_in(
                epoch,
                block.round(),
                block.id(),
                0..self.len(),
            ));
            blocks.push(block);
        }
        blocks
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
