//! The mempool (M4, E4.4): bounded, deterministic, per-sender nonce lanes.
//!
//! - Admission (D-86): a transaction must decode, fit `max_tx_bytes`, carry a
//!   valid signature (D-17), and have a nonce from its sender's committed next
//!   nonce up to [`MempoolLimits::nonce_window`] ahead. A known transaction ID
//!   is a duplicate; another transaction for a sender and nonce already held
//!   is refused (first seen wins; there are no fees to replace by).
//! - Reaping (D-144): round-robin across senders, one transaction per sender
//!   per pass, each sender contributing the contiguous run of held nonces
//!   after those the new block's uncommitted ancestors already carry (its
//!   committed nonce when they carry none). A transaction in a proposal on
//!   another branch is reaped again: that proposal is not in the new
//!   block's chain, so skipping its nonces would leave a gap. Reaped
//!   transactions, and held transactions seen in another leader's proposal,
//!   are in flight (reported, and never evicted) until they commit or
//!   [`MempoolLimits::in_flight_views`] views pass.
//! - Bounds and eviction (D-110): total transactions and bytes, and
//!   transactions per sender. A sender's *ready* transactions are the
//!   contiguous run from its committed nonce; the rest wait behind a gap.
//!   Ready transactions are never evicted, so an admitted transaction that
//!   could be proposed is not lost to overload. When the pool is full, a
//!   newcomer that would be ready evicts the highest waiting nonce of the
//!   sender with the most waiting (not in flight); a newcomer that would
//!   wait behind a gap evicts nothing and is refused. Choosing the victim
//!   costs O(log n) (D-143): each sender's waiting count is kept in an
//!   ordered index, updated whenever its lane changes.
//! - Expiry (D-143): a transaction still waiting behind a gap
//!   [`MempoolLimits::waiting_views`] views after it was admitted leaves the
//!   pool, so a gap that never fills does not hold its room forever.
//! - Commit: [`Mempool::committed`] advances senders' nonces and drops what
//!   they make stale.
//!
//! Deterministic and free of I/O and clocks (D-89): ordered maps only, and
//! time is counted in views supplied by the caller.

// D-185: no float arithmetic in core crates (tests may use it).
#![cfg_attr(not(test), deny(clippy::float_arithmetic))]

use std::collections::BTreeMap;
use std::fmt;

use sagittarius_types::{
    AccountId, Hasher, ProtocolContext, ProtocolLimits, Round, Transaction, TxId, Verifier,
    account_id,
};

/// Local bounds; not consensus data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MempoolLimits {
    pub max_txs: usize,
    pub max_bytes: usize,
    pub per_sender: usize,
    /// Nonces accepted: `next..next + nonce_window`.
    pub nonce_window: u64,
    /// Views after which an in-flight transaction is no longer in flight.
    pub in_flight_views: u64,
    /// Views after admission at which a transaction still waiting behind a
    /// gap expires (D-143).
    pub waiting_views: u64,
}

impl MempoolLimits {
    /// D-86.
    pub const DEFAULT: Self = Self {
        max_txs: 10_000,
        max_bytes: 64 << 20,
        per_sender: 64,
        nonce_window: 64,
        in_flight_views: 8,
        waiting_views: 1_000,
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
    /// The pool's view when it was admitted.
    since: Round,
}

#[derive(Clone, Debug, Default)]
struct Lane {
    /// Committed next nonce, as last known.
    next: u64,
    txs: BTreeMap<u64, Entry>,
}

impl Lane {
    /// Length of the contiguous run of held nonces from `next`.
    fn ready_len(&self, next: u64) -> u64 {
        (next..)
            .zip(self.txs.range(next..))
            .take_while(|(expected, (nonce, _))| *expected == **nonce)
            .count() as u64
    }

    /// Transactions behind a gap that are not in flight, the ones eviction
    /// and expiry may drop.
    fn waiting(&self) -> impl DoubleEndedIterator<Item = (&u64, &Entry)> {
        let first_gap = self.next + self.ready_len(self.next);
        self.txs
            .range(first_gap..)
            .filter(|(_, e)| e.in_flight.is_none())
    }

    fn summary(&self) -> Option<Waiting> {
        let highest = *self.waiting().next_back()?.0;
        let (count, bytes) = self
            .waiting()
            .fold((0, 0), |(c, b), (_, e)| (c + 1, b + e.bytes.len()));
        Some(Waiting {
            count,
            bytes,
            highest,
        })
    }
}

/// A sender's waiting transactions, as indexed for eviction (D-143).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Waiting {
    count: usize,
    bytes: usize,
    highest: u64,
}

/// Counters for operators and tests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MempoolStats {
    pub admitted: u64,
    pub duplicates: u64,
    pub rejected: u64,
    pub evicted: u64,
    /// Waiting transactions that expired (D-143).
    pub expired: u64,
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
    /// The latest view the pool was told of; admission records it.
    view: Round,
    /// D-143: each sender's waiting transactions, and the eviction order
    /// over them (most waiting first, ties to the larger account ID).
    waiting: BTreeMap<AccountId, Waiting>,
    victims: std::collections::BTreeSet<(usize, AccountId)>,
    waiting_txs: usize,
    waiting_bytes: usize,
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
            // D-157: from version 2 a transaction's entry carries a kind byte.
            protocol: Transaction::submission_limits(&protocol, &context),
            limits,
            lanes: BTreeMap::new(),
            ids: BTreeMap::new(),
            bytes: 0,
            cursor: None,
            seen: BTreeMap::new(),
            view: Round::new(0),
            waiting: BTreeMap::new(),
            victims: std::collections::BTreeSet::new(),
            waiting_txs: 0,
            waiting_bytes: 0,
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
        // Every refusal that needs no signature comes first (D-110): under
        // overload most refusals are for the window or a full pool, and a
        // signature check per refusal would cost the capacity it protects.
        let account = account_id(&self.hasher, &tx.sender);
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
        let ready = held.map_or(nonce == next, |l| nonce == next + l.ready_len(next));
        if !self.has_room(ready, bytes.len()) {
            return Err(Rejection::PoolFull);
        }
        tx.verify(&self.context, &self.protocol, &self.hasher, &self.verifier)
            .map_err(|e| match e {
                sagittarius_types::TransactionError::TooLarge { .. } => Rejection::Malformed,
                sagittarius_types::TransactionError::Signature(_) => Rejection::BadSignature,
            })?;
        self.make_room(ready, bytes.len())?;
        let lane = self.lanes.entry(account).or_default();
        lane.next = next;
        lane.txs.insert(
            nonce,
            Entry {
                id,
                bytes: bytes.to_vec(),
                in_flight: self.seen.get(&id).copied(),
                since: self.view,
            },
        );
        self.ids.insert(id, (account, nonce));
        self.bytes += bytes.len();
        self.refresh(&account);
        Ok(Admitted {
            id,
            account,
            nonce,
            fresh: true,
        })
    }

    /// Whether a transaction of `size` bytes fits, possibly by evicting
    /// waiting transactions (only for a `ready` newcomer).
    fn has_room(&self, ready: bool, size: usize) -> bool {
        let fits = |txs: usize, bytes: usize| {
            txs < self.limits.max_txs && bytes + size <= self.limits.max_bytes
        };
        if fits(self.ids.len(), self.bytes) {
            return true;
        }
        if !ready {
            return false;
        }
        // Evicting every waiting transaction not in flight is the most room
        // eviction can make.
        fits(
            self.ids.len() - self.waiting_txs,
            self.bytes - self.waiting_bytes,
        )
    }

    /// Evicts waiting transactions until one of `size` bytes fits, or
    /// refuses (D-110). Only a newcomer that would be `ready` evicts.
    fn make_room(&mut self, ready: bool, size: usize) -> Result<(), Rejection> {
        while self.ids.len() + 1 > self.limits.max_txs || self.bytes + size > self.limits.max_bytes
        {
            if !ready {
                return Err(Rejection::PoolFull);
            }
            // The sender with the most waiting transactions; ties go to the
            // larger account ID.
            let Some(&(_, victim)) = self.victims.last() else {
                return Err(Rejection::PoolFull);
            };
            let highest = self.waiting[&victim].highest;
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
        self.refresh(account);
    }

    /// Re-indexes `account`'s waiting transactions after its lane changed.
    fn refresh(&mut self, account: &AccountId) {
        if let Some(old) = self.waiting.remove(account) {
            self.victims.remove(&(old.count, *account));
            self.waiting_txs -= old.count;
            self.waiting_bytes -= old.bytes;
        }
        let Some(new) = self.lanes.get(account).and_then(Lane::summary) else {
            return;
        };
        self.victims.insert((new.count, *account));
        self.waiting_txs += new.count;
        self.waiting_bytes += new.bytes;
        self.waiting.insert(*account, new);
    }

    /// Ends in-flight marks older than [`MempoolLimits::in_flight_views`],
    /// forgets proposals that old, and drops waiting transactions older than
    /// [`MempoolLimits::waiting_views`] (D-143).
    fn expire(&mut self, view: Round) {
        self.view = self.view.max(view);
        let horizon = self.limits.in_flight_views;
        let patience = self.limits.waiting_views;
        let now = self.view.get();
        self.seen
            .retain(|_, at| at.get().saturating_add(horizon) >= now);
        let mut changed = Vec::new();
        let mut expired = Vec::new();
        for (account, lane) in &mut self.lanes {
            let mut touched = false;
            for entry in lane.txs.values_mut() {
                if entry
                    .in_flight
                    .is_some_and(|at| at.get().saturating_add(horizon) < now)
                {
                    entry.in_flight = None;
                    touched = true;
                }
            }
            expired.extend(
                lane.waiting()
                    .filter(|(_, e)| e.since.get().saturating_add(patience) < now)
                    .map(|(n, _)| (*account, *n)),
            );
            if touched {
                changed.push(*account);
            }
        }
        for account in &changed {
            self.refresh(account);
        }
        for (account, nonce) in expired {
            self.remove(&account, nonce);
            self.stats.expired += 1;
        }
    }

    /// The payload entries (D-157: transactions tagged from version 2) for a
    /// proposal at `view` whose parent's uncommitted chain carries
    /// `ancestry` (payload entries, oldest block first):
    /// round-robin across senders, each sender's contiguous nonces after
    /// those the ancestry carries, within `max_txs` and `max_bytes`
    /// (D-144). The transactions are in flight from now.
    pub fn reap<'b>(
        &mut self,
        max_txs: usize,
        max_bytes: usize,
        view: Round,
        ancestry: impl IntoIterator<Item = &'b [u8]>,
    ) -> Vec<Vec<u8>> {
        self.expire(view);
        // Each sender's next nonce after the ancestry, counted as execution
        // would: a transaction for the expected nonce advances it. (An entry
        // with a bad signature would not; only a Byzantine leader proposes
        // one, and it can leave a gap with a future nonce anyway.)
        let mut after: BTreeMap<AccountId, u64> = BTreeMap::new();
        for entry in ancestry {
            let Some(Ok(tx)) = Transaction::entry_body(entry, &self.context)
                .map(|bytes| Transaction::decode_entry(bytes, &self.protocol))
            else {
                continue;
            };
            let account = account_id(&self.hasher, &tx.sender);
            let Some(lane) = self.lanes.get(&account) else {
                continue;
            };
            let next = after.entry(account).or_insert(lane.next);
            if tx.nonce == *next {
                *next += 1;
            }
        }
        // Each sender's reapable run: the contiguous held nonces from there,
        // in flight or not (a mark from another branch does not count).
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
                let start = after.get(&a).copied().unwrap_or(lane.next);
                let run = (start..)
                    .zip(lane.txs.range(start..))
                    .take_while(|(expected, (nonce, _))| expected == *nonce)
                    .map(|(nonce, _)| nonce)
                    .collect();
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
                let entry =
                    Transaction::to_entry(&self.lanes[account].txs[&nonce].bytes, &self.context);
                if used + entry.len() > max_bytes {
                    full = true;
                    break;
                }
                used += entry.len();
                out.push(entry);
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
        let touched: std::collections::BTreeSet<AccountId> =
            taken.iter().map(|(a, _)| *a).collect();
        for account in &touched {
            self.refresh(account);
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
        for entry in entries {
            let Some(id) =
                Transaction::entry_body(entry, &self.context).and_then(|b| self.id_of(b))
            else {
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
                self.refresh(&account);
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
            self.refresh(&account);
        }
    }
}
