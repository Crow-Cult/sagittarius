//! Latency samples for the performance baseline (D-97).
//!
//! Exact durations in microseconds, kept in bounded rings (the oldest are
//! dropped), served at `GET /samples` and cleared by `POST /samples/drain`:
//!
//! - `finality`: from this node broadcasting its proposal to that block
//!   being finalized here;
//! - `inclusion`: from admitting a client's transaction to executing it in a
//!   finalized block (submission to receipt);
//! - `timeout_views`: how long each view lasted that this node left by
//!   timing out.
//!
//! The pending start times are bounded too, so an unfinalized proposal or a
//! transaction that never commits costs nothing forever.

use std::collections::{BTreeMap, VecDeque};

use sagittarius_types::{BlockId, Round, TxId};
use serde_json::{Value, json};
use tokio::time::Instant;

/// Samples kept per kind.
pub const CAPACITY: usize = 100_000;

#[derive(Debug, Default)]
struct Ring(VecDeque<u64>);

impl Ring {
    fn push(&mut self, micros: u64) {
        if self.0.len() == CAPACITY {
            self.0.pop_front();
        }
        self.0.push_back(micros);
    }
}

fn micros(since: Instant) -> u64 {
    u64::try_from(since.elapsed().as_micros()).unwrap_or(u64::MAX)
}

/// Start times waiting for their end, bounded by insertion order.
#[derive(Debug)]
struct Pending<K: Ord + Copy> {
    at: BTreeMap<K, Instant>,
    order: VecDeque<K>,
}

impl<K: Ord + Copy> Default for Pending<K> {
    fn default() -> Self {
        Self {
            at: BTreeMap::new(),
            order: VecDeque::new(),
        }
    }
}

impl<K: Ord + Copy> Pending<K> {
    fn start(&mut self, key: K) {
        if self.at.insert(key, Instant::now()).is_none() {
            self.order.push_back(key);
        }
        while self.order.len() > CAPACITY {
            if let Some(old) = self.order.pop_front() {
                self.at.remove(&old);
            }
        }
    }

    fn end(&mut self, key: &K) -> Option<u64> {
        self.at.remove(key).map(micros)
    }
}

#[derive(Debug, Default)]
pub struct Samples {
    finality: Ring,
    inclusion: Ring,
    timeout_views: Ring,
    proposed: Pending<BlockId>,
    admitted: Pending<TxId>,
    view: Option<(Round, Instant)>,
    timed_out: Option<Round>,
}

impl Samples {
    pub fn proposed(&mut self, block: BlockId) {
        self.proposed.start(block);
    }

    pub fn finalized(&mut self, block: &BlockId) {
        if let Some(us) = self.proposed.end(block) {
            self.finality.push(us);
        }
    }

    pub fn admitted(&mut self, tx: TxId) {
        self.admitted.start(tx);
    }

    pub fn executed(&mut self, tx: &TxId) {
        if let Some(us) = self.admitted.end(tx) {
            self.inclusion.push(us);
        }
    }

    /// This node broadcast a timeout for `view`.
    pub fn timed_out(&mut self, view: Round) {
        self.timed_out = Some(view);
    }

    /// The node is in `view` now; a view left by timing out is a sample.
    pub fn in_view(&mut self, view: Round) {
        match self.view {
            Some((current, _)) if current == view => {}
            Some((current, since)) => {
                if self.timed_out == Some(current) {
                    self.timeout_views.push(micros(since));
                }
                self.view = Some((view, Instant::now()));
            }
            None => self.view = Some((view, Instant::now())),
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "unit": "us",
            "finality": self.finality.0,
            "inclusion": self.inclusion.0,
            "timeout_views": self.timeout_views.0,
        })
    }

    /// Clears the recorded samples (not the pending start times).
    pub fn drain(&mut self) {
        self.finality.0.clear();
        self.inclusion.0.clear();
        self.timeout_views.0.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sagittarius_types::Digest;

    #[test]
    fn samples_pair_starts_with_ends_and_count_only_timed_out_views() {
        let mut s = Samples::default();
        let b = BlockId::new(Digest::new([1; 32]));
        s.finalized(&b);
        s.proposed(b);
        s.finalized(&b);
        s.finalized(&b);
        let t = TxId::new(Digest::new([2; 32]));
        s.admitted(t);
        s.executed(&t);
        s.in_view(Round::new(1));
        s.in_view(Round::new(2));
        s.timed_out(Round::new(2));
        s.in_view(Round::new(3));
        let j = s.to_json();
        assert_eq!(j["finality"].as_array().unwrap().len(), 1);
        assert_eq!(j["inclusion"].as_array().unwrap().len(), 1);
        assert_eq!(
            j["timeout_views"].as_array().unwrap().len(),
            1,
            "only view 2"
        );
        s.drain();
        assert!(s.to_json()["finality"].as_array().unwrap().is_empty());
    }
}
