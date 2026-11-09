//! The executor a genesis names (D-123): one type for the node and the
//! simulator, whichever application the chain runs.

use sagittarius_execution::{BodyLimits, ExecutionError, KvExecutor};
use sagittarius_orderbook::ExchangeExecutor;
use sagittarius_types::{
    AccountId, ExecutionResult, Executor, ExecutorSnapshot, Hasher, Height, ValidatedBlock,
    Verifier,
};

use crate::genesis::{Application, ValidatedGenesis};

#[derive(Clone, Debug)]
pub enum AppExecutor<H, V> {
    KeyValue(Box<KvExecutor<H, V>>),
    Exchange(Box<ExchangeExecutor<H, V>>),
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
        match genesis.application() {
            Application::KeyValue => Self::KeyValue(Box::new(KvExecutor::new(
                hasher,
                verifier,
                context,
                limits,
                BodyLimits::DEFAULT,
            ))),
            Application::Exchange(exchange) => Self::Exchange(Box::new(
                ExchangeExecutor::new(hasher, verifier, context, limits, exchange)
                    .expect("a validated genesis builds its exchange"),
            )),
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

    /// The order book, if this chain runs the exchange.
    pub fn exchange(&self) -> Option<&sagittarius_orderbook::Exchange> {
        match self {
            Self::KeyValue(_) => None,
            Self::Exchange(e) => Some(e.state()),
        }
    }

    /// The short kind of a receipt this executor wrote (`applied`,
    /// `stale`, `gapped`, `bad-signature`, `malformed`), or `undecodable`.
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
