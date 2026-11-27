//! The order book behind the `Executor` interface (E5.3, D-123, D-124).
//!
//! Per payload entry, in block order, admission follows D-61 exactly as the
//! toy executor does: an entry that is not a transaction or is too large is
//! `Malformed` (a set change on a version 2 chain gets `SetChange` instead,
//! D-162); a bad signature is `BadSignature`; a stale or gapped nonce
//! changes nothing. Otherwise the nonce advances and the body must decode
//! (else `Malformed`). The admitted transactions then run together in the
//! D-112 phases, and each gets `Applied` with one result per action.
//!
//! From version 4 (D-209, D-212), wallet actions (kind `0x02`) approve and
//! revoke agent keys of wallet accounts, and agent transactions (kind
//! `0x03`) place and cancel orders for them, admitted in block order with
//! the transactions; see `docs/orderbook.md`.
//!
//! ```text
//! Receipt = 0x00 Applied ‖ Vec<ActionResult>
//!         | 0x01 StaleNonce ‖ expected u64 ‖ got u64
//!         | 0x02 GappedNonce ‖ expected u64 ‖ got u64
//!         | 0x03 BadSignature
//!         | 0x04 Malformed
//!         | 0x05 SetChange ‖ outcome u8              (version 2, D-162)
//!         | 0x06 AgentRefused ‖ refusal u8           (version 4, D-212)
//!         | 0x07 Wallet ‖ outcome u8                 (version 4, D-212)
//!         | 0x09 Evidence ‖ outcome u8 [‖ slashed u64 ‖ rate_ppb u32]  (version 5, D-220)
//! state_root = BLAKE3(StateRoot domain, height u64 ‖ block_id [32] ‖ accumulator)
//! ```

use sagittarius_execution::ExecutionError;
use sagittarius_execution::system::{SetChangeOutcome, SystemState, set_change_body};
use sagittarius_types::{
    AccountId, Decode, DecodeError, DecodeLimits, Digest, Domain, ENTRY_AGENT_TRANSACTION,
    ENTRY_EVIDENCE, ENTRY_REGISTRATION, ENTRY_WALLET_ACTION, Encode, EpochNumber, Evidence,
    ExecutionResult, Executor, ExecutorSnapshot, HashedIds, Hasher, Height, ProtocolContext,
    ProtocolLimits, PublicKeyBytes, Reader, SignatureError, Transaction, TransactionError,
    ValidatedBlock, VerifiedTransaction, Verifier, WalletVerifier, Wire, account_id, decode_exact,
    decode_exact_with, entries_hash,
};

use crate::action::{Action, Body};
use crate::config::Config;
use crate::exchange::{Admitted, Exchange, RegistrationOutcome, StakeRefusal};
use crate::genesis::{ExchangeGenesis, GenesisError};
use crate::receipt::ActionResult;
use crate::wallet::{AgentRefusal, AgentTransaction, WalletAction, WalletOp, WalletOutcome};

/// One receipt per payload entry (D-124).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExchangeReceipt {
    /// The nonce advanced and every action ran; one result each.
    Applied(Vec<ActionResult>),
    StaleNonce {
        expected: u64,
        got: u64,
    },
    GappedNonce {
        expected: u64,
        got: u64,
    },
    BadSignature,
    /// Not a transaction, too large, or a signed and sequenced body that
    /// does not decode (the nonce still advances).
    Malformed,
    /// A set-change entry (D-149), version 2: accepted or why not.
    SetChange(SetChangeOutcome),
    /// An agent transaction refused by its agent's record or scope
    /// (version 4, D-212).
    AgentRefused(AgentRefusal),
    /// What a wallet action did (version 4, D-212).
    Wallet(WalletOutcome),
    /// What a registration did (version 5, D-220).
    Registration(RegistrationOutcome),
    /// What evidence did (version 5, D-220).
    Evidence(EvidenceOutcome),
}

/// What became of evidence (D-220), code 9.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EvidenceOutcome {
    /// Caught: removed for good, with the amount slashed now and the rate.
    Slashed {
        amount: u64,
        rate_ppb: u32,
    },
    AlreadyCaught,
    /// Its epoch ended more than the evidence window ago.
    TooOld,
    /// Its epoch has not begun.
    UnknownEpoch,
    /// The set it carries is not its epoch's.
    WrongSet,
    /// The offender is not in the set.
    NotMember,
}

impl EvidenceOutcome {
    pub fn code(self) -> u8 {
        match self {
            Self::Slashed { .. } => 0,
            Self::AlreadyCaught => 1,
            Self::TooOld => 2,
            Self::UnknownEpoch => 3,
            Self::WrongSet => 4,
            Self::NotMember => 5,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Slashed { .. } => "slashed",
            Self::AlreadyCaught => "already-caught",
            Self::TooOld => "too-old",
            Self::UnknownEpoch => "unknown-epoch",
            Self::WrongSet => "wrong-set",
            Self::NotMember => "not-member",
        }
    }
}

impl ExchangeReceipt {
    /// A short name, the same as the toy receipts'.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Applied(_) => "applied",
            Self::StaleNonce { .. } => "stale",
            Self::GappedNonce { .. } => "gapped",
            Self::BadSignature => "bad-signature",
            Self::Malformed => "malformed",
            Self::SetChange(_) => "set-change",
            Self::AgentRefused(_) => "agent-refused",
            Self::Wallet(_) => "wallet",
            Self::Registration(_) => "registration",
            Self::Evidence(_) => "evidence",
        }
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, DecodeError> {
        decode_exact(bytes, DecodeLimits::new(0, u32::MAX))
    }
}

impl Encode for ExchangeReceipt {
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Self::Applied(results) => {
                out.push(0);
                results.encode(out);
            }
            Self::StaleNonce { expected, got } => {
                out.push(1);
                expected.encode(out);
                got.encode(out);
            }
            Self::GappedNonce { expected, got } => {
                out.push(2);
                expected.encode(out);
                got.encode(out);
            }
            Self::BadSignature => out.push(3),
            Self::Malformed => out.push(4),
            Self::SetChange(outcome) => {
                out.push(5);
                outcome.encode(out);
            }
            Self::AgentRefused(refusal) => {
                out.push(6);
                out.push(refusal.code());
            }
            Self::Wallet(outcome) => {
                out.push(7);
                out.push(outcome.code());
            }
            Self::Registration(outcome) => {
                out.push(8);
                out.push(outcome.code());
            }
            Self::Evidence(outcome) => {
                out.push(9);
                out.push(outcome.code());
                if let EvidenceOutcome::Slashed { amount, rate_ppb } = outcome {
                    amount.encode(out);
                    rate_ppb.encode(out);
                }
            }
        }
    }
}

impl Decode for ExchangeReceipt {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        match u8::decode(reader)? {
            0 => Ok(Self::Applied(Vec::decode(reader)?)),
            1 => Ok(Self::StaleNonce {
                expected: u64::decode(reader)?,
                got: u64::decode(reader)?,
            }),
            2 => Ok(Self::GappedNonce {
                expected: u64::decode(reader)?,
                got: u64::decode(reader)?,
            }),
            3 => Ok(Self::BadSignature),
            4 => Ok(Self::Malformed),
            5 => Ok(Self::SetChange(SetChangeOutcome::decode(reader)?)),
            6 => AgentRefusal::from_code(u8::decode(reader)?)
                .map(Self::AgentRefused)
                .ok_or(DecodeError::Invalid("agent refusal")),
            7 => WalletOutcome::from_code(u8::decode(reader)?)
                .map(Self::Wallet)
                .ok_or(DecodeError::Invalid("wallet outcome")),
            8 => RegistrationOutcome::from_code(u8::decode(reader)?)
                .map(Self::Registration)
                .ok_or(DecodeError::Invalid("registration outcome")),
            9 => Ok(Self::Evidence(match u8::decode(reader)? {
                0 => EvidenceOutcome::Slashed {
                    amount: u64::decode(reader)?,
                    rate_ppb: u32::decode(reader)?,
                },
                1 => EvidenceOutcome::AlreadyCaught,
                2 => EvidenceOutcome::TooOld,
                3 => EvidenceOutcome::UnknownEpoch,
                4 => EvidenceOutcome::WrongSet,
                5 => EvidenceOutcome::NotMember,
                _ => return Err(DecodeError::Invalid("evidence outcome")),
            })),
            tag => Err(DecodeError::InvalidTag {
                type_name: "ExchangeReceipt",
                tag,
            }),
        }
    }
}

/// The spot exchange as an [`Executor`]: the commit cursor and replay
/// behavior of the toy executor, over [`Exchange`].
#[derive(Clone, Debug)]
pub struct ExchangeExecutor<H, V, W> {
    hasher: H,
    verifier: V,
    /// Checks wallet signatures (version 4, D-213).
    wallets: W,
    context: ProtocolContext,
    limits: ProtocolLimits,
    config: Config,
    state: Exchange,
    /// The validator sets, on version 2 chains (D-161).
    system: Option<SystemState>,
    last: Option<ExecutionResult>,
}

/// Where an entry's receipt comes from.
enum Slot {
    Done(ExchangeReceipt),
    /// The position among the admitted transactions.
    Admitted(usize),
}

impl<H: Hasher, V: Verifier, W: WalletVerifier> ExchangeExecutor<H, V, W> {
    /// The state at height 0, from the application genesis.
    pub fn new(
        hasher: H,
        verifier: V,
        wallets: W,
        context: ProtocolContext,
        limits: ProtocolLimits,
        genesis: &ExchangeGenesis,
    ) -> Result<Self, GenesisError> {
        let state = genesis.exchange(&hasher)?;
        Ok(Self {
            config: state.config().clone(),
            hasher,
            verifier,
            wallets,
            context,
            limits,
            state,
            system: None,
            last: None,
        })
    }

    /// Keeps the validator sets in state (version 2, D-161), starting from
    /// `system` at genesis.
    #[must_use]
    pub fn with_system(mut self, system: SystemState) -> Self {
        // D-220: epoch 0's record, on version 5 chains.
        if self.context.is_v5() {
            let hash = entries_hash(&self.hasher, system.epoch(), system.current());
            self.state
                .open_epoch(system.epoch(), hash, total_power(system.current()));
            self.state.commit(&self.hasher);
        }
        self.system = Some(system);
        self
    }

    pub fn system(&self) -> Option<&SystemState> {
        self.system.as_ref()
    }

    /// At a boundary height just executed, the next epoch's set hash
    /// (D-152, D-159).
    pub fn boundary_set_hash(&self, height: Height) -> Option<Digest> {
        self.system
            .as_ref()
            .and_then(|s| s.boundary_set_hash(&self.hasher, height))
    }

    pub fn state(&self) -> &Exchange {
        &self.state
    }

    pub fn account(&self, sender: &PublicKeyBytes) -> AccountId {
        account_id(&self.hasher, sender)
    }

    /// The sender's next expected nonce.
    pub fn nonce(&self, account: &AccountId) -> u64 {
        self.state.nonce(account)
    }

    pub fn last_result(&self) -> Option<&ExecutionResult> {
        self.last.as_ref()
    }

    /// `BLAKE3(StateRoot, height ‖ block_id ‖ accumulator)`, as of the last
    /// commit.
    pub fn root_at(&self, height: Height, block_id: &sagittarius_types::BlockId) -> Digest {
        let mut preimage = Vec::with_capacity(8 + 32 + 2_048);
        height.encode(&mut preimage);
        block_id.encode(&mut preimage);
        let acc = match &self.system {
            None => self.state.accumulator().clone(),
            Some(system) => self.state.accumulator().combined(system.accumulator()),
        };
        preimage.extend_from_slice(&acc.to_bytes());
        self.hasher.digest(Domain::StateRoot, &preimage)
    }

    /// Admits one payload entry, decoded and signature-checked with the rest
    /// of its block (`None`: it does not decode).
    fn admit(
        &mut self,
        checked: Option<Result<VerifiedTransaction, TransactionError>>,
    ) -> Result<(AccountId, Body), ExchangeReceipt> {
        let verified = match checked {
            None | Some(Err(TransactionError::TooLarge { .. })) => {
                return Err(ExchangeReceipt::Malformed);
            }
            Some(Err(TransactionError::Signature(_))) => {
                return Err(ExchangeReceipt::BadSignature);
            }
            Some(Ok(v)) => v,
        };
        let account = verified.account();
        let tx = verified.transaction();
        let expected = self.state.nonce(&account);
        if tx.nonce < expected {
            return Err(ExchangeReceipt::StaleNonce {
                expected,
                got: tx.nonce,
            });
        }
        if tx.nonce > expected {
            return Err(ExchangeReceipt::GappedNonce {
                expected,
                got: tx.nonce,
            });
        }
        self.state.advance_nonce(account);
        self.body(&tx.body)
            .map(|body| (account, body))
            .ok_or(ExchangeReceipt::Malformed)
    }

    /// A signed body, decoded: before version 5 Bond and Unbond do not
    /// decode (D-220).
    fn body(&self, bytes: &[u8]) -> Option<Body> {
        Body::decode(bytes)
            .ok()
            .filter(|b| self.context.is_v5() || !b.actions.iter().any(Action::is_stake))
    }

    /// Runs a wallet action (version 4, D-212): decode, the keys it names,
    /// the wallet's signature, the wallet account's nonce, then the action.
    fn wallet_action(&mut self, bytes: &[u8], now: u64) -> ExchangeReceipt {
        let Ok(action) = WalletAction::from_entry(bytes, self.limits.max_tx_bytes) else {
            return ExchangeReceipt::Malformed;
        };
        // D-142: an agent, and a Solana wallet, is a usable canonical key.
        let solana_ok = match &action.wallet {
            crate::wallet::Wallet::Solana(key) => self.verifier.check_key(key).is_ok(),
            crate::wallet::Wallet::Ethereum(_) => true,
        };
        let agent_ok = action
            .op
            .agent()
            .is_none_or(|agent| self.verifier.check_key(agent).is_ok());
        // D-220: Bond and Unbond do not decode before version 5.
        if !solana_ok || !agent_ok || (action.op.is_stake() && !self.context.is_v5()) {
            return ExchangeReceipt::Malformed;
        }
        if action.verify(&self.context, &self.wallets).is_err() {
            return ExchangeReceipt::BadSignature;
        }
        let account = action.account(&self.hasher);
        let expected = self.state.nonce(&account);
        if action.nonce != expected {
            return nonce_receipt(expected, action.nonce);
        }
        self.state.advance_nonce(account);
        ExchangeReceipt::Wallet(match action.op {
            WalletOp::Approve { agent, name } => {
                self.state
                    .approve_agent(account, agent, action.nonce, name, now)
            }
            WalletOp::Revoke { agent } => self.state.revoke_agent(account, agent),
            WalletOp::Bond { validator, amount } => wallet_stake(
                self.state.bond(account, validator, amount),
                WalletOutcome::Bonded,
            ),
            WalletOp::Unbond { validator, amount } => wallet_stake(
                self.state.unbond(account, validator, amount, now),
                WalletOutcome::Unbonded,
            ),
        })
    }

    /// A registration (version 5, D-220): decode, the key, its signature,
    /// then what registering would do.
    fn registration(&mut self, body: &[u8]) -> ExchangeReceipt {
        match self.check_registration(body) {
            Ok(r) => {
                let validator = r.validator(&HashedIds(&self.hasher));
                ExchangeReceipt::Registration(self.state.register(validator, r.operator))
            }
            Err(receipt) => receipt,
        }
    }

    /// What executing registration `body` would do, without doing it
    /// (D-222: the node's admission): `Ok` when it would register.
    ///
    /// # Errors
    ///
    /// The receipt it would get instead.
    pub fn check_registration(
        &self,
        body: &[u8],
    ) -> Result<sagittarius_types::Registration, ExchangeReceipt> {
        if !self.context.is_v5() {
            return Err(ExchangeReceipt::Malformed);
        }
        let Ok(r) = decode_exact::<sagittarius_types::Registration>(body, DecodeLimits::new(0, 0))
        else {
            return Err(ExchangeReceipt::Malformed);
        };
        if self.verifier.check_key(&r.key).is_err() {
            return Err(ExchangeReceipt::Malformed);
        }
        if !r.verify(self.context, &self.verifier) {
            return Err(ExchangeReceipt::BadSignature);
        }
        match self
            .state
            .check_registration(&r.validator(&HashedIds(&self.hasher)))
        {
            RegistrationOutcome::Registered => Ok(r),
            other => Err(ExchangeReceipt::Registration(other)),
        }
    }

    /// Admits an agent transaction (version 4, D-212) whose signature was
    /// checked with the block's: the agent's record, its nonce, the body,
    /// then its scope (place and cancel only).
    fn admit_agent(
        &mut self,
        checked: Option<(AgentTransaction, Result<(), SignatureError>)>,
        now: u64,
    ) -> Result<(AccountId, Body), ExchangeReceipt> {
        let Some((tx, signature)) = checked else {
            return Err(ExchangeReceipt::Malformed);
        };
        if signature.is_err() {
            return Err(ExchangeReceipt::BadSignature);
        }
        let Some(record) = self.state.agent(&tx.account, &tx.agent) else {
            return Err(ExchangeReceipt::AgentRefused(AgentRefusal::UnknownAgent));
        };
        if record.approval != tx.approval {
            return Err(ExchangeReceipt::AgentRefused(AgentRefusal::OtherApproval));
        }
        if record.expires_at <= now {
            return Err(ExchangeReceipt::AgentRefused(AgentRefusal::Expired));
        }
        if tx.nonce != record.nonce {
            return Err(nonce_receipt(record.nonce, tx.nonce));
        }
        self.state.advance_agent_nonce(tx.account, tx.agent);
        let body = self.body(&tx.body).ok_or(ExchangeReceipt::Malformed)?;
        if body
            .actions
            .iter()
            .any(|a| !matches!(a, Action::Place { .. } | Action::Cancel { .. }))
        {
            return Err(ExchangeReceipt::AgentRefused(AgentRefusal::NotPermitted));
        }
        Ok((tx.account, body))
    }

    /// The block's agent transactions decoded and their signatures checked
    /// as one batch (D-137), by entry; `None` for every other entry, or one
    /// that does not decode.
    fn check_agents(
        &self,
        entries: &[Vec<u8>],
    ) -> Vec<Option<(AgentTransaction, Result<(), SignatureError>)>> {
        let decoded: Vec<Option<AgentTransaction>> = entries
            .iter()
            .map(|entry| match entry.split_first() {
                Some((&ENTRY_AGENT_TRANSACTION, body)) if self.context.is_v4() => {
                    AgentTransaction::from_entry(body, self.limits.max_tx_bytes).ok()
                }
                _ => None,
            })
            .collect();
        let preimages: Vec<Vec<u8>> = decoded
            .iter()
            .flatten()
            .map(|tx| tx.preimage(&self.context))
            .collect();
        let checks: Vec<_> = decoded
            .iter()
            .flatten()
            .zip(&preimages)
            .map(|(tx, p)| tx.check(p))
            .collect();
        let mut answers = self.verifier.verify_batch(&checks).into_iter();
        drop(checks);
        decoded
            .into_iter()
            .map(|tx| {
                tx.map(|tx| {
                    let answer = answers.next().unwrap_or(Err(SignatureError::BadSignature));
                    (tx, answer)
                })
            })
            .collect()
    }
}

/// A wallet Bond or Unbond's outcome (D-220).
fn wallet_stake(outcome: Result<(), StakeRefusal>, done: WalletOutcome) -> WalletOutcome {
    match outcome {
        Ok(()) => done,
        Err(StakeRefusal::NotOperator) => WalletOutcome::NotOperator,
        Err(StakeRefusal::KeyRemoved) => WalletOutcome::KeyRemoved,
        Err(StakeRefusal::ZeroAmount) => WalletOutcome::ZeroAmount,
        Err(StakeRefusal::InsufficientBalance) => WalletOutcome::InsufficientBalance,
        Err(StakeRefusal::InsufficientBond) => WalletOutcome::InsufficientBond,
    }
}

/// A set's total power for an epoch record; a set's powers sum within `u64`
/// on any chain genesis and set changes can make (D-220).
fn total_power(entries: &[sagittarius_types::ValidatorEntry]) -> u64 {
    entries
        .iter()
        .map(|v| v.voting_power.get())
        .fold(0u64, u64::saturating_add)
}

impl<H: Hasher, V: Verifier, W: WalletVerifier> ExchangeExecutor<H, V, W> {
    /// Evidence (version 5, D-218, D-220), cheapest checks first (D-110):
    /// decode, its epoch, the epoch's record and set, membership, a key
    /// already caught, then both signatures as one batch.
    fn evidence(&mut self, body: &[u8], now: u64) -> ExchangeReceipt {
        let (evidence, member, total) = match self.check_evidence(body, now) {
            Ok(checked) => checked,
            Err(receipt) => return receipt,
        };
        let (amount, rate_ppb) = self.state.catch(
            member.id,
            evidence.epoch,
            member.voting_power.get(),
            total,
            now,
        );
        ExchangeReceipt::Evidence(EvidenceOutcome::Slashed { amount, rate_ppb })
    }

    /// What executing evidence `body` at block time `now` would refuse it
    /// for, without executing it (D-221: the node's admission): `Ok` with
    /// the evidence, the offender's entry and its epoch's total power when
    /// it would catch someone.
    ///
    /// # Errors
    ///
    /// The receipt it would get instead.
    pub fn check_evidence(
        &self,
        body: &[u8],
        now: u64,
    ) -> Result<(Evidence, sagittarius_types::ValidatorEntry, u64), ExchangeReceipt> {
        if !self.context.is_v5() {
            return Err(ExchangeReceipt::Malformed);
        }
        let Some(system) = &self.system else {
            return Err(ExchangeReceipt::Malformed);
        };
        let wire = Wire::with_epochs(
            self.context.protocol_version(),
            self.limits,
            system.epoch_length(),
        );
        if body.len() > usize::try_from(self.limits.max_tx_bytes).unwrap_or(usize::MAX) {
            return Err(ExchangeReceipt::Malformed);
        }
        let Ok(evidence) = decode_exact_with::<Evidence>(body, &wire) else {
            return Err(ExchangeReceipt::Malformed);
        };
        let ids = HashedIds(&self.hasher);
        if evidence.check(&ids, &self.verifier).is_err() {
            return Err(ExchangeReceipt::Malformed);
        }
        let refuse = |o| Err(ExchangeReceipt::Evidence(o));
        if evidence.epoch > system.epoch() {
            return refuse(EvidenceOutcome::UnknownEpoch);
        }
        let window = self.config.bonding().map_or(0, |b| b.evidence_window_ms);
        let Some(times) = self.state.epoch_times(evidence.epoch).copied() else {
            return refuse(EvidenceOutcome::TooOld);
        };
        if times.ended_at != 0 && now.saturating_sub(times.ended_at) > window {
            return refuse(EvidenceOutcome::TooOld);
        }
        if evidence.set_hash(&self.hasher) != times.set_hash {
            return refuse(EvidenceOutcome::WrongSet);
        }
        let Some(member) = evidence.member().copied() else {
            return refuse(EvidenceOutcome::NotMember);
        };
        if self.state.is_caught(&member.id) {
            return refuse(EvidenceOutcome::AlreadyCaught);
        }
        if !evidence.verify(self.context, &self.verifier) {
            return Err(ExchangeReceipt::BadSignature);
        }
        Ok((evidence, member, times.total_power))
    }

    /// After the boundary block of `epoch` (version 5, D-219, D-220): the
    /// epoch ends, and the set that takes over drops caught keys and members
    /// below the minimum bond.
    fn close_epoch(&mut self, epoch: EpochNumber, now: u64) -> Result<(), ExecutionError> {
        let Some(system) = &mut self.system else {
            return Ok(());
        };
        let members: Vec<_> = system.current().iter().map(|v| v.id).collect();
        self.state.close_epoch(epoch, now, &members);
        let min_bond = self.config.bonding().map_or(0, |b| b.min_bond);
        let next = system.next_validators().to_vec();
        let kept: Vec<_> = next
            .iter()
            .filter(|v| !self.state.is_caught(&v.id) && self.state.bonded(&v.id) >= min_bond)
            .copied()
            .collect();
        if kept.is_empty() {
            return Err(ExecutionError::NoValidators { epoch: epoch.get() });
        }
        if kept.len() != next.len() {
            system.set_next(&self.hasher, kept);
        }
        self.state.commit(&self.hasher);
        Ok(())
    }
}

fn nonce_receipt(expected: u64, got: u64) -> ExchangeReceipt {
    if got < expected {
        ExchangeReceipt::StaleNonce { expected, got }
    } else {
        ExchangeReceipt::GappedNonce { expected, got }
    }
}

impl<H: Hasher, V: Verifier, W: WalletVerifier> ExchangeExecutor<H, V, W> {
    /// The book and system section of `snapshot`, in the format this
    /// chain's version uses (D-164).
    fn decode_snapshot(
        &self,
        snapshot: &ExecutorSnapshot,
    ) -> Result<(Exchange, Option<SystemState>), ExecutionError> {
        let bad = |_| ExecutionError::BadSnapshot("state does not decode");
        let Some(system) = &self.system else {
            return Exchange::from_bytes(self.config.clone(), &self.hasher, &snapshot.state)
                .map(|s| (s, None))
                .map_err(bad);
        };
        let (&version, rest) = snapshot
            .state
            .split_first()
            .ok_or(ExecutionError::BadSnapshot("empty snapshot"))?;
        let expected = if self.context.is_v5() {
            crate::exchange::SNAPSHOT_VERSION_STAKE
        } else if self.context.is_v4() {
            crate::exchange::SNAPSHOT_VERSION_AGENTS
        } else {
            crate::exchange::SNAPSHOT_VERSION_SYSTEM
        };
        if version != expected {
            return Err(ExecutionError::BadSnapshot(
                "snapshot format of another version",
            ));
        }
        // Agent names are the snapshot's only byte strings (D-212).
        let max_bytes = u32::try_from(crate::wallet::MAX_NAME).expect("a short name");
        let mut reader = Reader::new(rest, DecodeLimits::new(max_bytes, u32::MAX));
        let state = if self.context.is_v5() {
            Exchange::decode_with_stake(self.config.clone(), &self.hasher, &mut reader)
        } else if self.context.is_v4() {
            Exchange::decode_with_agents(self.config.clone(), &self.hasher, &mut reader)
        } else {
            Exchange::decode_contents(self.config.clone(), &self.hasher, &mut reader)
        }
        .map_err(bad)?;
        let restored =
            SystemState::decode_section(&self.hasher, system.epoch_length(), &mut reader)
                .map_err(bad)?;
        reader.finish().map_err(bad)?;
        if restored.epoch() != restored.epoch_of(snapshot.height) {
            return Err(ExecutionError::BadSnapshot(
                "system epoch is not the height's",
            ));
        }
        Ok((state, Some(restored)))
    }
}

impl<H: Hasher, V: Verifier, W: WalletVerifier> ExchangeExecutor<H, V, W> {
    /// Enters the epoch of the block at `height`, at block time `now`;
    /// D-220: on version 5 a new epoch's record is written, and records
    /// past the evidence window go.
    fn enter(&mut self, height: Height, now: u64) {
        let Some(system) = &mut self.system else {
            return;
        };
        let before = system.epoch();
        system.enter(&self.hasher, height);
        if self.context.is_v5() {
            if system.epoch() != before {
                let hash = entries_hash(&self.hasher, system.epoch(), system.current());
                self.state
                    .open_epoch(system.epoch(), hash, total_power(system.current()));
            }
            self.state.prune_epochs(now);
        }
    }

    /// Before a block's entries at `now` (version 5, D-220): the block's
    /// time for unbonding, and unbonding funds released whose validator is
    /// in neither the current nor the pending set.
    fn release(&mut self, now: u64) {
        self.state.set_time(now);
        let Some(system) = &self.system else {
            return;
        };
        if !self.context.is_v5() {
            return;
        }
        let current = system.current();
        let pending = system.pending().unwrap_or_default();
        let member =
            |v: &sagittarius_types::ValidatorId| current.iter().chain(pending).any(|e| e.id == *v);
        self.state.release_unbonded(now, member);
    }

    /// The receipt of an entry that runs whole at admission: a set change
    /// (D-162), evidence and registrations (version 5, D-220) and wallet
    /// actions (version 4, D-212); `None` for any other entry.
    fn at_admission(&mut self, entry: &[u8], now: u64) -> Option<ExchangeReceipt> {
        if let Some(body) = set_change_body(entry, &self.context)
            && self.system.is_some()
        {
            return Some(self.set_change(body));
        }
        Some(match entry.split_first()? {
            (&ENTRY_EVIDENCE, body) if self.context.is_v5() => self.evidence(body, now),
            (&ENTRY_REGISTRATION, body) if self.context.is_v5() => self.registration(body),
            (&ENTRY_WALLET_ACTION, body) if self.context.is_v4() => self.wallet_action(body, now),
            _ => return None,
        })
    }

    /// A set-change entry's receipt (D-162); D-219: on version 5 a caught
    /// key may never return.
    fn set_change(&mut self, body: &[u8]) -> ExchangeReceipt {
        let Some(system) = &mut self.system else {
            return ExchangeReceipt::Malformed;
        };
        let state = &self.state;
        let v5 = self.context.is_v5();
        let removed = |id: &sagittarius_types::ValidatorId| v5 && state.is_caught(id);
        system
            .apply_set_change_removing(body, &self.context, &self.hasher, &self.verifier, &removed)
            .map_or(ExchangeReceipt::Malformed, ExchangeReceipt::SetChange)
    }
}

impl<H: Hasher, V: Verifier, W: WalletVerifier> Executor for ExchangeExecutor<H, V, W> {
    type Error = ExecutionError;

    fn apply_committed(
        &mut self,
        block: &ValidatedBlock,
    ) -> Result<ExecutionResult, ExecutionError> {
        let applied = self.applied_height();
        if let Some(last) = &self.last
            && block.height() == applied
        {
            return if last.block_id == block.id() {
                Ok(last.clone())
            } else {
                Err(ExecutionError::Conflict { height: applied })
            };
        }
        let expected = applied.checked_next().unwrap_or(applied);
        if block.height() != expected {
            return Err(ExecutionError::OutOfOrder {
                expected,
                found: block.height(),
            });
        }
        let now = block.timestamp().map_or(0, sagittarius_types::Millis::get);
        self.enter(block.height(), now);
        self.release(now);
        let mut admitted = Vec::new();
        let mut slots = Vec::new();
        let entries = block.payload().transactions();
        // One batch of signature checks for the whole block (D-137).
        let checked = Transaction::verify_entries(
            entries,
            &self.context,
            &self.limits,
            &self.hasher,
            &self.verifier,
        );
        let mut agents = self.check_agents(entries).into_iter();
        // Version 4 expiry and version 5 evidence run on the block's own time
        // (D-138, D-212, D-220).
        for (index, (entry, checked)) in entries.iter().zip(checked).enumerate() {
            let agent = agents.next().flatten();
            if let Some(receipt) = self.at_admission(entry, now) {
                slots.push(Slot::Done(receipt));
                continue;
            }
            let admitted_entry = match entry.split_first() {
                Some((&ENTRY_AGENT_TRANSACTION, _)) if self.context.is_v4() => {
                    self.admit_agent(agent, now)
                }
                _ => self.admit(checked),
            };
            match admitted_entry {
                Ok((sender, body)) => {
                    slots.push(Slot::Admitted(admitted.len()));
                    admitted.push(Admitted {
                        tx_index: u32::try_from(index).expect("blocks hold under 2^32 entries"),
                        sender,
                        actions: body.actions,
                    });
                }
                Err(receipt) => slots.push(Slot::Done(receipt)),
            }
        }
        let mut results: Vec<Option<Vec<ActionResult>>> = self
            .state
            .execute(&self.hasher, block.height().get(), &admitted)
            .into_iter()
            .map(Some)
            .collect();
        // D-220: the boundary block closes its epoch.
        if self.context.is_v5()
            && let Some(system) = &self.system
            && system
                .boundary_set_hash(&self.hasher, block.height())
                .is_some()
        {
            let epoch = system.epoch();
            self.close_epoch(epoch, now)?;
        }
        let receipts = slots
            .into_iter()
            .map(|slot| {
                match slot {
                    Slot::Done(receipt) => receipt,
                    Slot::Admitted(i) => {
                        ExchangeReceipt::Applied(results[i].take().expect("one result list each"))
                    }
                }
                .to_canonical_bytes()
            })
            .collect();
        let result = ExecutionResult {
            block_id: block.id(),
            height: block.height(),
            state_root: self.root_at(block.height(), &block.id()),
            receipts,
        };
        self.last = Some(result.clone());
        Ok(result)
    }

    fn applied_height(&self) -> Height {
        self.last.as_ref().map_or(Height::ZERO, |r| r.height)
    }

    fn snapshot(&self) -> Option<ExecutorSnapshot> {
        self.last.as_ref().map(|last| ExecutorSnapshot {
            height: last.height,
            block_id: last.block_id,
            state_root: last.state_root,
            state: match &self.system {
                None => self.state.to_bytes(),
                // D-164: the contents, then the system section.
                Some(system) if !self.context.is_v4() => {
                    let mut out = vec![crate::exchange::SNAPSHOT_VERSION_SYSTEM];
                    self.state.encode_contents(&mut out);
                    system.encode_section(&mut out);
                    out
                }
                // D-220: the contents, the agents, the stake, then the system
                // section.
                Some(system) if self.context.is_v5() => {
                    let mut out = vec![crate::exchange::SNAPSHOT_VERSION_STAKE];
                    self.state.encode_contents(&mut out);
                    self.state.encode_agents(&mut out);
                    self.state.encode_stake(&mut out);
                    system.encode_section(&mut out);
                    out
                }
                // D-212: the contents, the agents, then the system section.
                Some(system) => {
                    let mut out = vec![crate::exchange::SNAPSHOT_VERSION_AGENTS];
                    self.state.encode_contents(&mut out);
                    self.state.encode_agents(&mut out);
                    system.encode_section(&mut out);
                    out
                }
            },
        })
    }

    fn restore(&mut self, snapshot: &ExecutorSnapshot) -> Result<(), ExecutionError> {
        if snapshot.height == Height::ZERO {
            return Err(ExecutionError::BadSnapshot("height zero"));
        }
        let (state, system) = self.decode_snapshot(snapshot)?;
        let previous = std::mem::replace(&mut self.state, state);
        let previous_system = std::mem::replace(&mut self.system, system);
        if self.root_at(snapshot.height, &snapshot.block_id) != snapshot.state_root {
            self.state = previous;
            self.system = previous_system;
            return Err(ExecutionError::BadSnapshot("root does not recompute"));
        }
        self.last = Some(ExecutionResult {
            block_id: snapshot.block_id,
            height: snapshot.height,
            state_root: snapshot.state_root,
            receipts: Vec::new(),
        });
        Ok(())
    }
}
