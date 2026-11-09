//! Fetch routing (D-84): which peer a fetch asks, which answers count, and
//! when a fetch has failed. Pure: the runtime supplies the clock.

use std::collections::BTreeMap;

use sagittarius_types::{FetchId, ValidatorId};
use tokio::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Outstanding {
    /// The peer asked, or `None` if none was connected.
    peer: Option<ValidatorId>,
    deadline: Instant,
}

/// Fetches in flight.
#[derive(Debug, Default)]
pub struct Fetches {
    outstanding: BTreeMap<FetchId, Outstanding>,
    /// Answers refused: unknown fetch, expired, or from a peer not asked.
    pub dropped: u64,
    pub failed: u64,
}

impl Fetches {
    /// The peer for `fetch` among `connected` (sorted): chosen by the fetch
    /// ID, so a retry, which has a new ID, asks another peer.
    pub fn choose(fetch: FetchId, connected: &[ValidatorId]) -> Option<ValidatorId> {
        if connected.is_empty() {
            return None;
        }
        let i = usize::try_from(fetch.get() % connected.len() as u64).unwrap_or(0);
        Some(connected[i])
    }

    /// Records `fetch` as sent to `peer` (or to nobody) until `deadline`.
    pub fn start(&mut self, fetch: FetchId, peer: Option<ValidatorId>, deadline: Instant) {
        self.outstanding
            .insert(fetch, Outstanding { peer, deadline });
    }

    /// Whether an answer to `fetch` from `from` reaches the reducer: only
    /// from the peer asked, once, before the deadline.
    pub fn answer(&mut self, fetch: FetchId, from: ValidatorId) -> bool {
        match self.outstanding.get(&fetch) {
            Some(o) if o.peer == Some(from) => {
                self.outstanding.remove(&fetch);
                true
            }
            _ => {
                self.dropped += 1;
                false
            }
        }
    }

    /// The earliest deadline, if any fetch is outstanding.
    pub fn next_deadline(&self) -> Option<Instant> {
        self.outstanding.values().map(|o| o.deadline).min()
    }

    /// Removes and returns every fetch whose deadline has passed, in ID order.
    pub fn expire(&mut self, now: Instant) -> Vec<FetchId> {
        let expired: Vec<FetchId> = self
            .outstanding
            .iter()
            .filter(|(_, o)| o.deadline <= now)
            .map(|(f, _)| *f)
            .collect();
        for f in &expired {
            self.outstanding.remove(f);
        }
        self.failed += expired.len() as u64;
        expired
    }

    pub fn len(&self) -> usize {
        self.outstanding.len()
    }

    pub fn is_empty(&self) -> bool {
        self.outstanding.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sagittarius_types::Digest;
    use std::time::Duration;

    fn id(b: u8) -> ValidatorId {
        ValidatorId::new(Digest::new([b; 32]))
    }

    #[test]
    fn retries_rotate_and_only_the_asked_peer_answers_in_time() {
        let peers = [id(1), id(2), id(3)];
        let chosen: Vec<_> = (1..=4)
            .map(|f| Fetches::choose(FetchId::new(f), &peers).unwrap())
            .collect();
        assert_eq!(chosen, [id(2), id(3), id(1), id(2)]);
        assert_eq!(Fetches::choose(FetchId::new(1), &[]), None);

        let now = Instant::now();
        let later = now + Duration::from_millis(100);
        let mut f = Fetches::default();
        f.start(FetchId::new(1), Some(id(2)), later);
        f.start(FetchId::new(2), None, now);
        assert!(!f.answer(FetchId::new(1), id(3)), "not the peer asked");
        assert!(!f.answer(FetchId::new(9), id(2)), "unknown fetch");
        assert!(!f.answer(FetchId::new(2), id(2)), "nobody was asked");
        assert_eq!(f.next_deadline(), Some(now));
        assert_eq!(f.expire(now), [FetchId::new(2)]);
        assert!(f.answer(FetchId::new(1), id(2)));
        assert!(!f.answer(FetchId::new(1), id(2)), "answered once");
        assert_eq!((f.dropped, f.failed, f.len()), (4, 1, 0));
    }
}
