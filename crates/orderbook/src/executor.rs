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
//! state_root = BLAKE3(StateRoot domain, height u64 ‖ block_id [32] ‖ accumulator)
//! ```

use sagittarius_execution::ExecutionError;
use sagittarius_execution::system::{SetChangeOutcome, SystemState, set_change_body};
use sagittarius_types::{
    AccountId, Decode, DecodeError, DecodeLimits, Digest, Domain, ENTRY_AGENT_TRANSACTION,
    ENTRY_WALLET_ACTION, Encode, ExecutionResult, Executor, ExecutorSnapshot, Hasher, Height,
    ProtocolContext, ProtocolLimits, PublicKeyBytes, Reader, SignatureError, Transaction,
    TransactionError, ValidatedBlock, VerifiedTransaction, Verifier, WalletVerifier, account_id,
    decode_exact,
};

use crate::action::{Action, Body};
use crate::config::Config;
use crate::exchange::{Admitted, Exchange};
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
        Body::decode(&tx.body)
            .map(|body| (account, body))
            .map_err(|_| ExchangeReceipt::Malformed)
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
        if !solana_ok || self.verifier.check_key(action.op.agent()).is_err() {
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
        })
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
        let body = Body::decode(&tx.body).map_err(|_| ExchangeReceipt::Malformed)?;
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
        let expected = if self.context.is_v4() {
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
        let state = if self.context.is_v4() {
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
        if let Some(system) = &mut self.system {
            system.enter(&self.hasher, block.height());
        }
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
        // Version 4 expiry runs on the block's own time (D-138, D-212).
        let now = block.timestamp().map_or(0, sagittarius_types::Millis::get);
        for (index, (entry, checked)) in entries.iter().zip(checked).enumerate() {
            let agent = agents.next().flatten();
            if let (Some(body), Some(system)) =
                (set_change_body(entry, &self.context), &mut self.system)
            {
                let receipt = system
                    .apply_set_change(body, &self.context, &self.hasher, &self.verifier)
                    .map_or(ExchangeReceipt::Malformed, ExchangeReceipt::SetChange);
                slots.push(Slot::Done(receipt));
                continue;
            }
            let admitted_entry = match entry.split_first() {
                Some((&ENTRY_WALLET_ACTION, body)) if self.context.is_v4() => {
                    slots.push(Slot::Done(self.wallet_action(body, now)));
                    continue;
                }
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
