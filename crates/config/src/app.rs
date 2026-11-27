//! The executor a genesis names (D-123): one type for the node and the
//! simulator, whichever application the chain runs.

use sagittarius_crypto::WalletChecks;
use sagittarius_execution::{BodyLimits, ExecutionError, KvExecutor, SystemState};
use sagittarius_orderbook::ExchangeExecutor;
use sagittarius_types::{
    AccountId, ExecutionResult, Executor, ExecutorSnapshot, Hasher, Height, ValidatedBlock,
    Verifier,
};

use crate::genesis::{Application, ValidatedGenesis};

#[derive(Clone, Debug)]
pub enum AppExecutor<H, V> {
    KeyValue(Box<KvExecutor<H, V>>),
    /// Wallet signatures are checked by `sagittarius-crypto` (D-213).
    Exchange(Box<ExchangeExecutor<H, V, WalletChecks>>),
}

impl<H: Hasher, V: Verifier> AppExecutor<H, V> {
    /// The executor at height 0 for `genesis`.
    ///
    /// # Panics
    ///
    /// Never for a validated genesis: validation built the exchange once.
    pub fn new(genesis: &ValidatedGenesis, hasher: H, verifier: V) -> Self {
        let context = *genesis.context();
        let limits = *genesis.limits();
        // D-161: from version 2 the validator sets are part of the state.
        let system = genesis.epoch_length().map(|length| {
            SystemState::genesis(&hasher, length, genesis.config().validators.clone())
        });
        match genesis.application() {
            Application::KeyValue => {
                let executor =
                    KvExecutor::new(hasher, verifier, context, limits, BodyLimits::DEFAULT);
                Self::KeyValue(Box::new(match system {
                    Some(system) => executor.with_system(system),
                    None => executor,
                }))
            }
            Application::Exchange(exchange) => {
                let executor = ExchangeExecutor::new(
                    hasher,
                    verifier,
                    WalletChecks,
                    context,
                    limits,
                    exchange,
                )
                .expect("a validated genesis builds its exchange");
                Self::Exchange(Box::new(match system {
                    Some(system) => executor.with_system(system),
                    None => executor,
                }))
            }
        }
    }

    /// The validator sets, on a version 2 chain (D-161).
    pub fn system(&self) -> Option<&SystemState> {
        match self {
            Self::KeyValue(e) => e.system(),
            Self::Exchange(e) => e.system(),
        }
    }

    /// Right after executing the boundary height `height`, the hash of the
    /// set that runs the next epoch (D-152, D-159); `None` elsewhere.
    pub fn boundary_set_hash(&self, height: Height) -> Option<sagittarius_types::Digest> {
        match self {
            Self::KeyValue(e) => e.boundary_set_hash(height),
            Self::Exchange(e) => e.boundary_set_hash(height),
        }
    }

    /// The sender's next expected nonce.
    pub fn nonce(&self, account: &AccountId) -> u64 {
        match self {
            Self::KeyValue(e) => e.nonce(account),
            Self::Exchange(e) => e.nonce(account),
        }
    }

    pub fn last_result(&self) -> Option<&ExecutionResult> {
        match self {
            Self::KeyValue(e) => e.last_result(),
            Self::Exchange(e) => e.last_result(),
        }
    }

    /// The key-value state, if this chain runs the toy application.
    pub fn key_value(&self) -> Option<&sagittarius_execution::KvState> {
        match self {
            Self::KeyValue(e) => Some(e.state()),
            Self::Exchange(_) => None,
        }
    }

    /// D-221: what executing evidence `body` now would do, without doing it:
    /// `Ok` with the offender's ID when it would catch someone, else why
    /// not. `None` on the key-value application.
    pub fn check_evidence(
        &self,
        body: &[u8],
        now: u64,
    ) -> Option<Result<sagittarius_types::ValidatorId, &'static str>> {
        match self {
            Self::KeyValue(_) => None,
            Self::Exchange(e) => Some(
                e.check_evidence(body, now)
                    .map(|(_, member, _)| member.id)
                    .map_err(|r| match r {
                        sagittarius_orderbook::ExchangeReceipt::Evidence(o) => o.name(),
                        other => other.kind(),
                    }),
            ),
        }
    }

    /// D-222: what executing registration `body` would do, without doing it:
    /// `Ok` with the registration when it would register, else why not.
    /// `None` on the key-value application.
    pub fn check_registration(
        &self,
        body: &[u8],
    ) -> Option<Result<sagittarius_types::Registration, &'static str>> {
        match self {
            Self::KeyValue(_) => None,
            Self::Exchange(e) => Some(e.check_registration(body).map_err(|r| match r {
                sagittarius_orderbook::ExchangeReceipt::Registration(o) => o.name(),
                other => other.kind(),
            })),
        }
    }

    /// The order book, if this chain runs the exchange.
    pub fn exchange(&self) -> Option<&sagittarius_orderbook::Exchange> {
        match self {
            Self::KeyValue(_) => None,
            Self::Exchange(e) => Some(e.state()),
        }
    }

    /// The short kind of a receipt this executor wrote (`applied`,
    /// `stale`, `gapped`, `bad-signature`, `malformed`, `set-change`), or
    /// `undecodable`.
    pub fn receipt_kind(&self, receipt: &[u8]) -> &'static str {
        match self {
            Self::KeyValue(_) => sagittarius_execution::Receipt::from_bytes(receipt)
                .map_or("undecodable", |r| r.kind()),
            Self::Exchange(_) => sagittarius_orderbook::ExchangeReceipt::from_bytes(receipt)
                .map_or("undecodable", |r| r.kind()),
        }
    }
}

impl<H: Hasher, V: Verifier> Executor for AppExecutor<H, V> {
    type Error = ExecutionError;

    fn apply_committed(
        &mut self,
        block: &ValidatedBlock,
    ) -> Result<ExecutionResult, ExecutionError> {
        match self {
            Self::KeyValue(e) => e.apply_committed(block),
            Self::Exchange(e) => e.apply_committed(block),
        }
    }

    fn applied_height(&self) -> Height {
        match self {
            Self::KeyValue(e) => e.applied_height(),
            Self::Exchange(e) => e.applied_height(),
        }
    }

    fn snapshot(&self) -> Option<ExecutorSnapshot> {
        match self {
            Self::KeyValue(e) => e.snapshot(),
            Self::Exchange(e) => e.snapshot(),
        }
    }

    fn restore(&mut self, snapshot: &ExecutorSnapshot) -> Result<(), ExecutionError> {
        match self {
            Self::KeyValue(e) => e.restore(snapshot),
            Self::Exchange(e) => e.restore(snapshot),
        }
    }
}
