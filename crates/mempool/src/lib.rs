//! The mempool (M4, E4.4): bounded, deterministic, per-sender nonce lanes.
//!
//! - Admission (D-86): a transaction must decode, fit `max_tx_bytes`, carry a
//!   valid signature (D-17), and have a nonce from its sender's committed next
//!   nonce up to [`MempoolLimits::nonce_window`] ahead. A known transaction ID
//!   is a duplicate; another transaction for a sender and nonce already held
//!   is refused (first seen wins; there are no fees to replace by).
//! - Reaping: round-robin across senders, one transaction per sender per
//!   pass, each sender contributing only the contiguous run of nonces after
//!   its committed nonce that is not already in flight. Reaped transactions,
//!   and held transactions seen in another leader's proposal, are in flight
//!   until they commit or [`MempoolLimits::in_flight_views`] views pass.
//! - Bounds and eviction: total transactions and bytes, and transactions per
//!   sender. When the pool is full, the highest nonce of the sender holding
//!   the most is evicted, unless that would drop the newcomer's own sender's
//!   lower nonce for a higher one, or everything it holds is in flight.
//! - Commit: [`Mempool::committed`] advances senders' nonces and drops what
//!   they make stale.
//!
//! Deterministic and free of I/O and clocks (D-89): ordered maps only, and
//! time is counted in views supplied by the caller.

use std::collections::BTreeMap;
use std::fmt;

use sagittarius_types::{
    AccountId, Hasher, ProtocolContext, ProtocolLimits, Round, Transaction, TxId, Verifier,
};

/// Local bounds; not consensus data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MempoolLimits {
    pub max_txs: usize,
    pub max_bytes: usize,
    pub per_sender: usize,
    /// Nonces accepted: `next..next + nonce_window`.
    pub nonce_window: u64,
    /// Views after which an in-flight transaction is eligible again.
    pub in_flight_views: u64,
}

impl MempoolLimits {
    /// D-86.
    pub const DEFAULT: Self = Self {
        max_txs: 10_000,
        max_bytes: 64 << 20,
        per_sender: 64,
        nonce_window: 64,
        in_flight_views: 8,
    };
}

impl Default for MempoolLimits {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Where admission reads a sender's committed next nonce (the executor).
pub trait Nonces {
    fn next_nonce(&self, account: &AccountId) -> u64;
}

impl<F: Fn(&AccountId) -> u64> Nonces for F {
    fn next_nonce(&self, account: &AccountId) -> u64 {
        self(account)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rejection {
    /// Not a canonical transaction within `max_tx_bytes`.
    Malformed,
    BadSignature,
    /// At or below the sender's committed nonce.
    Stale {
        nonce: u64,
        next: u64,
    },
    /// Beyond the nonce window.
    TooFarAhead {
        nonce: u64,
        next: u64,
    },
    /// Another transaction holds this sender and nonce.
    NonceTaken {
        nonce: u64,
    },
    SenderFull,
    PoolFull,
}

impl fmt::Display for Rejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Malformed => write!(f, "malformed transaction"),
            Self::BadSignature => write!(f, "bad signature"),
            Self::Stale { nonce, next } => write!(f, "nonce {nonce} is stale (next is {next})"),
            Self::TooFarAhead { nonce, next } => {
                write!(f, "nonce {nonce} is too far ahead of {next}")
            }
            Self::NonceTaken { nonce } => write!(f, "nonce {nonce} is taken"),
            Self::SenderFull => write!(f, "sender has too many pending transactions"),
            Self::PoolFull => write!(f, "mempool is full"),
        }
    }
}

impl std::error::Error for Rejection {}

/// A successful admission.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Admitted {
    pub id: TxId,
    pub account: AccountId,
    pub nonce: u64,
    /// `false` if the pool already held it.
    pub fresh: bool,
}

/// What the pool knows about a transaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TxState {
    Pending,
    /// Reaped or seen in a proposal at this view.
    InFlight(Round),
}

#[derive(Clone, Debug)]
struct Entry {
    id: TxId,
    bytes: Vec<u8>,
    in_flight: Option<Round>,
}

#[derive(Clone, Debug, Default)]
struct Lane {
    /// Committed next nonce, as last known.
    next: u64,
    txs: BTreeMap<u64, Entry>,
}

/// Counters for operators and tests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MempoolStats {
    pub admitted: u64,
    pub duplicates: u64,
    pub rejected: u64,
    pub evicted: u64,
    pub committed: u64,
    pub reaped: u64,
}

pub struct Mempool<H, V> {
    hasher: H,
    verifier: V,
    context: ProtocolContext,
    protocol: ProtocolLimits,
    limits: MempoolLimits,
    lanes: BTreeMap<AccountId, Lane>,
    ids: BTreeMap<TxId, (AccountId, u64)>,
    bytes: usize,
    /// Reaping resumes after this sender (round-robin across reaps).
    cursor: Option<AccountId>,
    /// Transactions seen in recent proposals, by view, held or not: one that
    /// arrives by gossip after its proposal is admitted already in flight.
    seen: BTreeMap<TxId, Round>,
    stats: MempoolStats,
}

impl<H, V> fmt::Debug for Mempool<H, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Mempool")
            .field("txs", &self.ids.len())
            .field("bytes", &self.bytes)
            .field("senders", &self.lanes.len())
            .finish_non_exhaustive()
    }
}

impl<H: Hasher, V: Verifier> Mempool<H, V> {
    pub fn new(
        hasher: H,
        verifier: V,
        context: ProtocolContext,
        protocol: ProtocolLimits,
        limits: MempoolLimits,
    ) -> Self {
        Self {
            hasher,
            verifier,
            context,
            protocol,
            limits,
            lanes: BTreeMap::new(),
            ids: BTreeMap::new(),
            bytes: 0,
            cursor: None,
            seen: BTreeMap::new(),
            stats: MempoolStats::default(),
        }
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// Bytes of the transactions held.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    pub fn senders(&self) -> usize {
        self.lanes.len()
    }

    pub fn stats(&self) -> MempoolStats {
        self.stats
    }

    pub fn state(&self, id: &TxId) -> Option<TxState> {
        let (account, nonce) = self.ids.get(id)?;
        let entry = self.lanes.get(account)?.txs.get(nonce)?;
        Some(entry.in_flight.map_or(TxState::Pending, TxState::InFlight))
    }

    /// The transaction ID of a payload entry, if it decodes.
    pub fn id_of(&self, bytes: &[u8]) -> Option<TxId> {
        Transaction::decode_entry(bytes, &self.protocol)
            .ok()
            .map(|tx| tx.id(&self.hasher, &self.context))
    }

    /// Admits one canonical transaction (D-86).
    ///
    /// # Errors
    ///
    /// The [`Rejection`] reason; the pool is unchanged.
    pub fn admit(&mut self, bytes: &[u8], nonces: &impl Nonces) -> Result<Admitted, Rejection> {
        let result = self.try_admit(bytes, nonces);
        match &result {
            Ok(a) if a.fresh => self.stats.admitted += 1,
            Ok(_) => self.stats.duplicates += 1,
            Err(_) => self.stats.rejected += 1,
        }
        result
    }

    fn try_admit(&mut self, bytes: &[u8], nonces: &impl Nonces) -> Result<Admitted, Rejection> {
        let tx =
            Transaction::decode_entry(bytes, &self.protocol).map_err(|_| Rejection::Malformed)?;
        let id = tx.id(&self.hasher, &self.context);
        if let Some((account, nonce)) = self.ids.get(&id) {
            return Ok(Admitted {
                id,
                account: *account,
                nonce: *nonce,
                fresh: false,
            });
        }
        let nonce = tx.nonce;
        let verified = tx
            .verify(&self.context, &self.protocol, &self.hasher, &self.verifier)
            .map_err(|e| match e {
                sagittarius_types::TransactionError::TooLarge { .. } => Rejection::Malformed,
                sagittarius_types::TransactionError::Signature(_) => Rejection::BadSignature,
            })?;
        let account = verified.account();
        let committed = nonces.next_nonce(&account);
        let next = self
            .lanes
            .get(&account)
            .map_or(committed, |l| l.next.max(committed));
        if nonce < next {
            return Err(Rejection::Stale { nonce, next });
        }
        if nonce - next >= self.limits.nonce_window {
            return Err(Rejection::TooFarAhead { nonce, next });
        }
        let held = self.lanes.get(&account);
        if held.is_some_and(|l| l.txs.contains_key(&nonce)) {
            return Err(Rejection::NonceTaken { nonce });
        }
        if held.is_some_and(|l| l.txs.len() >= self.limits.per_sender) {
            return Err(Rejection::SenderFull);
        }
        self.make_room(account, nonce, bytes.len())?;
        let lane = self.lanes.entry(account).or_default();
        lane.next = next;
        lane.txs.insert(
            nonce,
            Entry {
                id,
                bytes: bytes.to_vec(),
                in_flight: self.seen.get(&id).copied(),
            },
        );
        self.ids.insert(id, (account, nonce));
        self.bytes += bytes.len();
        Ok(Admitted {
            id,
            account,
            nonce,
            fresh: true,
        })
    }

    /// Evicts until a transaction of `size` bytes fits, or refuses.
    fn make_room(&mut self, account: AccountId, nonce: u64, size: usize) -> Result<(), Rejection> {
        while self.ids.len() + 1 > self.limits.max_txs || self.bytes + size > self.limits.max_bytes
        {
            // The sender holding the most; ties go to the larger account ID.
            let victim = self
                .lanes
                .iter()
                .max_by_key(|(a, l)| (l.txs.len(), **a))
                .map(|(a, _)| *a)
                .ok_or(Rejection::PoolFull)?;
            let lane = &self.lanes[&victim];
            let Some((&highest, _)) = lane.txs.iter().rev().find(|(_, e)| e.in_flight.is_none())
            else {
                return Err(Rejection::PoolFull);
            };
            if victim == account && highest < nonce {
                return Err(Rejection::PoolFull);
            }
            self.remove(&victim, highest);
            self.stats.evicted += 1;
        }
        Ok(())
    }

    fn remove(&mut self, account: &AccountId, nonce: u64) {
        let Some(lane) = self.lanes.get_mut(account) else {
            return;
        };
        if let Some(entry) = lane.txs.remove(&nonce) {
            self.ids.remove(&entry.id);
            self.bytes -= entry.bytes.len();
        }
        if lane.txs.is_empty() {
            self.lanes.remove(account);
        }
    }

    /// Makes in-flight transactions older than the expiry eligible again,
    /// and forgets proposals that old.
    fn expire(&mut self, view: Round) {
        let horizon = self.limits.in_flight_views;
        self.seen
            .retain(|_, at| at.get().saturating_add(horizon) >= view.get());
        for lane in self.lanes.values_mut() {
            for entry in lane.txs.values_mut() {
                if entry
                    .in_flight
                    .is_some_and(|at| at.get().saturating_add(horizon) < view.get())
                {
                    entry.in_flight = None;
                }
            }
        }
    }

    /// The payload for a proposal at `view`: round-robin across senders,
    /// contiguous nonces only, within `max_txs` and `max_bytes`. The
    /// transactions are in flight from now.
    pub fn reap(&mut self, max_txs: usize, max_bytes: usize, view: Round) -> Vec<Vec<u8>> {
        self.expire(view);
        // Each sender's reapable run: walking contiguous nonces from its
        // committed nonce, past those already in flight, the eligible ones
        // up to the first gap or in-flight entry.
        let order: Vec<AccountId> = match self.cursor {
            Some(c) => self
                .lanes
                .range((std::ops::Bound::Excluded(c), std::ops::Bound::Unbounded))
                .chain(self.lanes.range(..=c))
                .map(|(a, _)| *a)
                .collect(),
            None => self.lanes.keys().copied().collect(),
        };
        let runs: Vec<(AccountId, Vec<u64>)> = order
            .into_iter()
            .map(|a| {
                let lane = &self.lanes[&a];
                let mut run = Vec::new();
                for (expected, (&nonce, entry)) in (lane.next..).zip(&lane.txs) {
                    if nonce != expected {
                        break;
                    }
                    match (entry.in_flight.is_some(), run.is_empty()) {
                        (true, true) => {}
                        (true, false) => break,
                        (false, _) => run.push(nonce),
                    }
                }
                (a, run)
            })
            .collect();
        let mut out = Vec::new();
        let mut used = 0usize;
        let mut taken: Vec<(AccountId, u64)> = Vec::new();
        let mut depth = 0;
        let mut full = false;
        while !full && out.len() < max_txs {
            let mut progress = false;
            for (account, run) in &runs {
                let Some(&nonce) = run.get(depth) else {
                    continue;
                };
                if out.len() >= max_txs {
                    full = true;
                    break;
                }
                let entry = &self.lanes[account].txs[&nonce];
                if used + entry.bytes.len() > max_bytes {
                    full = true;
                    break;
                }
                used += entry.bytes.len();
                out.push(entry.bytes.clone());
                taken.push((*account, nonce));
                progress = true;
            }
            if !progress {
                break;
            }
            depth += 1;
        }
        for (account, nonce) in &taken {
            if let Some(entry) = self
                .lanes
                .get_mut(account)
                .and_then(|l| l.txs.get_mut(nonce))
            {
                entry.in_flight = Some(view);
            }
        }
        if let Some((account, _)) = taken.last() {
            self.cursor = Some(*account);
        }
        self.stats.reaped += taken.len() as u64;
        out
    }

    /// Marks transactions in a proposal for `view` as in flight, so this
    /// node does not propose them again while that proposal is pending; a
    /// transaction not yet held is remembered for when gossip delivers it.
    pub fn observe_proposal<'b>(
        &mut self,
        entries: impl IntoIterator<Item = &'b [u8]>,
        view: Round,
    ) {
        self.expire(view);
        for bytes in entries {
            let Some(id) = self.id_of(bytes) else {
                continue;
            };
            if self.seen.len() < 2 * self.limits.max_txs {
                self.seen.insert(id, view);
            }
            let Some((account, nonce)) = self.ids.get(&id).copied() else {
                continue;
            };
            if let Some(entry) = self
                .lanes
                .get_mut(&account)
                .and_then(|l| l.txs.get_mut(&nonce))
            {
                entry.in_flight = Some(view);
            }
        }
    }

    /// Senders' committed next nonces after execution: drops every held
    /// transaction they make stale.
    pub fn committed(&mut self, nonces: impl IntoIterator<Item = (AccountId, u64)>) {
        for (account, next) in nonces {
            let Some(lane) = self.lanes.get_mut(&account) else {
                continue;
            };
            lane.next = lane.next.max(next);
            let stale: Vec<u64> = lane.txs.range(..lane.next).map(|(n, _)| *n).collect();
            for nonce in stale {
                self.remove(&account, nonce);
                self.stats.committed += 1;
            }
        }
    }
}
