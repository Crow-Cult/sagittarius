//! Signature checks off the consensus loop (D-107), in batches (D-137).
//!
//! Every transaction is checked by the mempool when it is admitted and by
//! the executor when its block executes, both on the node's single runtime
//! loop. With the shared [`CachedVerifier`] (D-106) the second check is a
//! lookup, and this module makes the first one a lookup too: transactions
//! from clients and from gossip are checked on Tokio's blocking pool before
//! they reach the loop, and those of a proposal are checked there while the
//! proposal goes on to consensus at once, so they are in the cache by the
//! time the block executes. The results here are only warm-up: the mempool
//! and the executor still decide, with the same answers.

use sagittarius_config::ValidatedGenesis;
use sagittarius_crypto::{Blake3Hasher, CachedVerifier};
use sagittarius_network::Inbound;
use sagittarius_types::{ConsensusMsg, ProtocolContext, ProtocolLimits, Transaction};
use tokio::sync::mpsc;

/// What a warm-up needs; cheap to clone.
#[derive(Clone, Debug)]
pub struct Preverify {
    context: ProtocolContext,
    limits: ProtocolLimits,
    verifier: CachedVerifier,
    /// The chain runs the exchange (D-123), so receipts are its (D-124).
    exchange: bool,
}

impl Preverify {
    pub fn new(genesis: &ValidatedGenesis, verifier: CachedVerifier) -> Self {
        Self {
            context: *genesis.context(),
            limits: *genesis.limits(),
            verifier,
            exchange: matches!(
                genesis.application(),
                sagittarius_config::Application::Exchange(_)
            ),
        }
    }

    /// Whether the chain runs the exchange (D-123).
    pub fn exchange(&self) -> bool {
        self.exchange
    }

    /// Checks the entries' signatures on this thread as one batch (D-137),
    /// filling the cache.
    pub fn warm(&self, entries: &[Vec<u8>]) {
        let _ = Transaction::verify_entries(
            entries,
            &self.context,
            &self.limits,
            &Blake3Hasher,
            &self.verifier,
        );
    }

    /// [`Preverify::warm`] on the blocking pool; hands the entries back.
    pub async fn warm_off_loop(&self, entries: Vec<Vec<u8>>) -> Vec<Vec<u8>> {
        let this = self.clone();
        let fallback = entries.clone();
        tokio::task::spawn_blocking(move || {
            this.warm(&entries);
            entries
        })
        .await
        .unwrap_or(fallback)
    }
}

/// Forwards every inbound message to the runtime. Gossiped transactions are
/// checked first, each batch in its own task so consensus messages behind
/// it are not held up; a proposal goes on at once while its transactions
/// are checked alongside.
pub fn stage(mut inbox: mpsc::Receiver<Inbound>, pre: Preverify) -> mpsc::Receiver<Inbound> {
    let (out, rx) = mpsc::channel(inbox.max_capacity());
    tokio::spawn(async move {
        while let Some(inbound) = inbox.recv().await {
            match &inbound.msg {
                ConsensusMsg::Transactions(payload) => {
                    let entries = payload.transactions.clone();
                    let (pre, out) = (pre.clone(), out.clone());
                    tokio::spawn(async move {
                        let _ = pre.warm_off_loop(entries).await;
                        let _ = out.send(inbound).await;
                    });
                }
                ConsensusMsg::Proposal(proposal) => {
                    let entries = proposal.block.payload.transactions.clone();
                    let pre = pre.clone();
                    tokio::spawn(async move {
                        let _ = pre.warm_off_loop(entries).await;
                    });
                    if out.send(inbound).await.is_err() {
                        return;
                    }
                }
                _ => {
                    if out.send(inbound).await.is_err() {
                        return;
                    }
                }
            }
        }
    });
    rx
}
