//! Signature checks off the consensus loop (D-107), in batches (D-137).
//!
//! Every transaction is checked by the mempool when it is admitted and by
//! the executor when its block executes, both on the node's single runtime
//! loop. With the shared [`CachedVerifier`] (D-106) the second check is a
//! lookup, and this module makes the first one a lookup too: transactions
//! from clients and from gossip are checked on Tokio's blocking pool before
//! they reach the loop, and those of a proposal are checked there once the
//! block tree has accepted it (the runtime starts that, D-146), so they are
//! in the cache by the time the block executes. The results here are only
//! warm-up: the mempool and the executor still decide, with the same answers.
//!
//! D-146: an honest peer gossips only transactions it admitted, so a
//! gossiped entry that does not decode or verify proves the peer faulty.
//! Its message is dropped, and its gossip is ignored for [`MUTE`].

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use sagittarius_config::ValidatedGenesis;
use sagittarius_crypto::{Blake3Hasher, CachedVerifier};
use sagittarius_network::Inbound;
use sagittarius_types::{
    ConsensusMsg, ProtocolContext, ProtocolLimits, Transaction, ValidatorId, Wire,
};
use tokio::sync::mpsc;

/// How long a peer's gossip is ignored after it carried a transaction that
/// does not decode or verify (D-146).
pub const MUTE: Duration = Duration::from_secs(60);

/// D-146: which peers' gossip is ignored, until when.
#[derive(Debug, Default)]
pub struct GossipGate {
    muted: BTreeMap<ValidatorId, Instant>,
}

impl GossipGate {
    /// Whether `peer`'s gossip is let through at `now`.
    pub fn open(&mut self, peer: &ValidatorId, now: Instant) -> bool {
        match self.muted.get(peer) {
            Some(until) if *until > now => false,
            Some(_) => {
                self.muted.remove(peer);
                true
            }
            None => true,
        }
    }

    /// Ignores `peer`'s gossip from `now` for [`MUTE`].
    pub fn mute(&mut self, peer: ValidatorId, now: Instant) {
        self.muted.insert(peer, now + MUTE);
    }
}

/// D-146 counters, shared by every clone of a [`Preverify`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GossipStats {
    /// Gossiped entries that did not decode or verify.
    pub bad_entries: u64,
    /// Times a peer was muted for them.
    pub mutes: u64,
    /// Gossip messages dropped: the faulty ones and those of muted peers.
    pub dropped: u64,
}

#[derive(Debug, Default)]
struct Shared {
    gate: Mutex<GossipGate>,
    bad_entries: AtomicU64,
    mutes: AtomicU64,
    dropped: AtomicU64,
}

/// What a warm-up needs; cheap to clone.
#[derive(Clone, Debug)]
pub struct Preverify {
    context: ProtocolContext,
    limits: ProtocolLimits,
    wire: Wire,
    verifier: CachedVerifier,
    /// The chain runs the exchange (D-123), so receipts are its (D-124).
    exchange: bool,
    shared: Arc<Shared>,
}

impl Preverify {
    /// The chain's decoding parameters (D-154).
    pub fn wire(&self) -> &Wire {
        &self.wire
    }

    pub fn new(genesis: &ValidatedGenesis, verifier: CachedVerifier) -> Self {
        Self {
            context: *genesis.context(),
            limits: *genesis.limits(),
            wire: genesis.wire(),
            verifier,
            exchange: matches!(
                genesis.application(),
                sagittarius_config::Application::Exchange(_)
            ),
            shared: Arc::default(),
        }
    }

    pub fn gossip_stats(&self) -> GossipStats {
        GossipStats {
            bad_entries: self.shared.bad_entries.load(Ordering::Relaxed),
            mutes: self.shared.mutes.load(Ordering::Relaxed),
            dropped: self.shared.dropped.load(Ordering::Relaxed),
        }
    }

    fn gate(&self) -> std::sync::MutexGuard<'_, GossipGate> {
        self.shared
            .gate
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether `peer`'s gossip is let through now; counts a drop if not.
    fn gossip_open(&self, peer: &ValidatorId) -> bool {
        let open = self.gate().open(peer, Instant::now());
        if !open {
            self.shared.dropped.fetch_add(1, Ordering::Relaxed);
        }
        open
    }

    /// `peer` gossiped `bad` entries that do not decode or verify.
    fn faulty_gossip(&self, peer: ValidatorId, bad: usize) {
        self.gate().mute(peer, Instant::now());
        self.shared
            .bad_entries
            .fetch_add(bad as u64, Ordering::Relaxed);
        self.shared.mutes.fetch_add(1, Ordering::Relaxed);
        self.shared.dropped.fetch_add(1, Ordering::Relaxed);
        tracing::warn!(
            peer = %peer,
            bad,
            "gossip carried transactions that do not verify; ignoring this peer's gossip for 60 s"
        );
    }

    /// Whether the chain runs the exchange (D-123).
    pub fn exchange(&self) -> bool {
        self.exchange
    }

    /// Checks the entries' signatures on this thread as one batch (D-137),
    /// filling the cache; returns how many do not decode or verify.
    pub fn warm(&self, entries: &[Vec<u8>]) -> usize {
        Transaction::verify_entries(
            entries,
            &self.context,
            &self.limits,
            &Blake3Hasher,
            &self.verifier,
        )
        .iter()
        .filter(|answer| !matches!(answer, Some(Ok(_))))
        .count()
    }

    /// D-214: checks wallet actions and agent transactions on this thread,
    /// agent signatures as one batch into the cache (D-137), wallet
    /// signatures one by one; D-221: evidence too, both its signatures as
    /// a batch. Returns how many do not decode or verify.
    pub fn warm_entries(&self, entries: &[Vec<u8>]) -> usize {
        use crate::entries::WalletEntry;
        use sagittarius_orderbook::wallet::Wallet;
        use sagittarius_types::Verifier as _;
        use sagittarius_types::{ENTRY_EVIDENCE, ENTRY_REGISTRATION};
        let (pooled, entries): (Vec<&Vec<u8>>, Vec<&Vec<u8>>) = entries.iter().partition(|e| {
            self.context.is_v5()
                && matches!(e.first(), Some(&(ENTRY_EVIDENCE | ENTRY_REGISTRATION)))
        });
        let ids = sagittarius_types::HashedIds(&Blake3Hasher);
        let bad_evidence = pooled
            .iter()
            .filter(|e| match e[0] {
                ENTRY_EVIDENCE => !sagittarius_types::decode_exact_with::<
                    sagittarius_types::Evidence,
                >(&e[1..], &self.wire)
                .is_ok_and(|ev| {
                    ev.check(&ids, &self.verifier).is_ok()
                        && ev.verify(self.context, &self.verifier)
                }),
                // D-222: a registration's key and signature.
                _ => !sagittarius_types::decode_exact::<sagittarius_types::Registration>(
                    &e[1..],
                    sagittarius_types::DecodeLimits::new(0, 0),
                )
                .is_ok_and(|r| {
                    self.verifier.check_key(&r.key).is_ok()
                        && r.verify(self.context, &self.verifier)
                }),
            })
            .count();
        let decoded: Vec<Option<WalletEntry>> = entries
            .iter()
            .map(|e| WalletEntry::decode(e, &self.context, &self.limits))
            .collect();
        let agents: Vec<&sagittarius_orderbook::AgentTransaction> = decoded
            .iter()
            .filter_map(|d| match d {
                Some(WalletEntry::Agent(t)) => Some(t),
                _ => None,
            })
            .collect();
        let preimages: Vec<Vec<u8>> = agents.iter().map(|t| t.preimage(&self.context)).collect();
        let checks: Vec<_> = agents
            .iter()
            .zip(&preimages)
            .map(|(t, p)| t.check(p))
            .collect();
        let mut bad = bad_evidence
            + self
                .verifier
                .verify_batch(&checks)
                .iter()
                .filter(|a| a.is_err())
                .count();
        for entry in &decoded {
            match entry {
                None => bad += 1,
                Some(WalletEntry::Action(action)) => {
                    let keys = action
                        .op
                        .agent()
                        .is_none_or(|a| self.verifier.check_key(a).is_ok())
                        && match &action.wallet {
                            Wallet::Solana(key) => self.verifier.check_key(key).is_ok(),
                            Wallet::Ethereum(_) => true,
                        };
                    if !keys
                        || action
                            .verify(&self.context, &sagittarius_crypto::WalletChecks)
                            .is_err()
                    {
                        bad += 1;
                    }
                }
                Some(WalletEntry::Agent(_)) => {}
            }
        }
        bad
    }

    /// [`Preverify::warm_entries`] on the blocking pool: the entries back,
    /// and how many do not decode or verify.
    pub async fn warm_entries_off_loop(&self, entries: Vec<Vec<u8>>) -> (Vec<Vec<u8>>, usize) {
        let this = self.clone();
        let fallback = (entries.clone(), entries.len());
        tokio::task::spawn_blocking(move || {
            let bad = this.warm_entries(&entries);
            (entries, bad)
        })
        .await
        .unwrap_or(fallback)
    }

    /// [`Preverify::warm`] on the blocking pool; the count of bad entries.
    async fn bad_off_loop(&self, entries: Vec<Vec<u8>>) -> usize {
        let this = self.clone();
        tokio::task::spawn_blocking(move || this.warm(&entries))
            .await
            .unwrap_or(0)
    }

    /// [`Preverify::warm`] on the blocking pool; hands the entries back.
    pub async fn warm_off_loop(&self, entries: Vec<Vec<u8>>) -> Vec<Vec<u8>> {
        let this = self.clone();
        let fallback = entries.clone();
        tokio::task::spawn_blocking(move || {
            let _ = this.warm(&entries);
            entries
        })
        .await
        .unwrap_or(fallback)
    }
}

/// Forwards every inbound message to the runtime. Gossiped transactions are
/// checked first, each batch in its own task (holding the peer's lane
/// permit, so a peer has at most its lane's worth in flight) so consensus
/// messages behind it are not held up; a batch with an entry that does not
/// decode or verify is dropped and mutes its peer, and a muted peer's
/// batches are dropped unchecked (D-146). Everything else, proposals
/// included, goes on at once: a proposal's transactions are checked only
/// once the block tree accepts it.
pub fn stage(mut inbox: mpsc::Receiver<Inbound>, pre: Preverify) -> mpsc::Receiver<Inbound> {
    let (out, rx) = mpsc::channel(inbox.max_capacity());
    tokio::spawn(async move {
        while let Some(inbound) = inbox.recv().await {
            if let ConsensusMsg::Transactions(payload) = &inbound.msg {
                let from = inbound.from;
                if !pre.gossip_open(&from) {
                    continue;
                }
                // Gossip carries bare transactions; checked as the payload
                // entries they would become (D-157).
                let entries = payload
                    .transactions
                    .iter()
                    .map(|tx| Transaction::to_entry(tx, &pre.context))
                    .collect();
                let (pre, out) = (pre.clone(), out.clone());
                tokio::spawn(async move {
                    match pre.bad_off_loop(entries).await {
                        0 => {
                            let _ = out.send(inbound).await;
                        }
                        bad => pre.faulty_gossip(from, bad),
                    }
                });
            } else if let ConsensusMsg::Entries(payload) = &inbound.msg {
                // D-214: wallet actions and agent transactions, by the same
                // gate and the same fault rule.
                let from = inbound.from;
                if !pre.gossip_open(&from) {
                    continue;
                }
                let entries = payload.transactions.clone();
                let (pre, out) = (pre.clone(), out.clone());
                tokio::spawn(async move {
                    match pre.warm_entries_off_loop(entries).await.1 {
                        0 => {
                            let _ = out.send(inbound).await;
                        }
                        bad => pre.faulty_gossip(from, bad),
                    }
                });
            } else if out.send(inbound).await.is_err() {
                return;
            }
        }
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_muted_peer_is_ignored_for_a_minute_and_others_are_not() {
        let net = sagittarius_testkit::TestNetwork::new(&[1, 1, 1, 1]);
        let (a, b) = (net.id(0), net.id(1));
        let mut gate = GossipGate::default();
        let t0 = Instant::now();
        assert!(gate.open(&a, t0));
        gate.mute(a, t0);
        assert!(!gate.open(&a, t0));
        assert!(!gate.open(&a, t0 + Duration::from_millis(59_999)));
        assert!(gate.open(&b, t0), "only the faulty peer");
        assert!(gate.open(&a, t0 + MUTE));
        assert!(gate.muted.is_empty(), "an expired mute is forgotten");
        // A second fault restarts the minute.
        gate.mute(a, t0);
        gate.mute(a, t0 + Duration::from_secs(30));
        assert!(!gate.open(&a, t0 + MUTE));
    }
}
