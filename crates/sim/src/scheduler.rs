//! Virtual time: events ordered by `(virtual_time, insertion_sequence)`, so
//! events at the same instant run in the order they were scheduled.

use std::collections::BTreeMap;

/// Position of a scheduled event; cancels it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key {
    pub time: u64,
    pub seq: u64,
}

#[derive(Clone, Debug)]
pub struct Scheduler<E> {
    now: u64,
    seq: u64,
    queue: BTreeMap<Key, E>,
}

impl<E> Default for Scheduler<E> {
    fn default() -> Self {
        Self {
            now: 0,
            seq: 0,
            queue: BTreeMap::new(),
        }
    }
}

impl<E> Scheduler<E> {
    /// Virtual milliseconds since the start.
    pub fn now(&self) -> u64 {
        self.now
    }

    /// Schedules `event` `delay` ms from now.
    pub fn push(&mut self, delay: u64, event: E) -> Key {
        self.push_at(self.now.saturating_add(delay), event)
    }

    /// Schedules at an absolute time, never earlier than now.
    pub fn push_at(&mut self, time: u64, event: E) -> Key {
        let key = Key {
            time: time.max(self.now),
            seq: self.seq,
        };
        self.seq += 1;
        self.queue.insert(key, event);
        key
    }

    pub fn cancel(&mut self, key: Key) -> Option<E> {
        self.queue.remove(&key)
    }

    /// The next event at or before `until`, advancing time to it.
    pub fn pop_until(&mut self, until: u64) -> Option<(Key, E)> {
        let (&key, _) = self.queue.first_key_value()?;
        if key.time > until {
            return None;
        }
        let event = self.queue.remove(&key)?;
        self.now = key.time;
        Some((key, event))
    }

    /// Moves time forward to `time` (never backwards).
    pub fn advance_to(&mut self, time: u64) {
        self.now = self.now.max(time);
    }

    pub fn next_time(&self) -> Option<u64> {
        self.queue.first_key_value().map(|(k, _)| k.time)
    }

    pub fn len(&self) -> usize {
        self.queue.len()
    }

    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    /// Removes every queued event for which `drop` holds.
    pub fn retain(&mut self, mut keep: impl FnMut(&E) -> bool) {
        self.queue.retain(|_, e| keep(e));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orders_by_time_then_insertion() {
        let mut s = Scheduler::default();
        s.push(10, "b");
        s.push(5, "a");
        s.push(10, "c");
        let k = s.push(7, "cancelled");
        assert_eq!(s.cancel(k), Some("cancelled"));
        let order: Vec<_> = std::iter::from_fn(|| s.pop_until(u64::MAX).map(|(_, e)| e)).collect();
        assert_eq!(order, ["a", "b", "c"]);
        assert_eq!(s.now(), 10);
    }

    #[test]
    fn never_schedules_into_the_past_and_stops_at_the_horizon() {
        let mut s = Scheduler::default();
        s.push(20, 1);
        assert!(s.pop_until(19).is_none());
        assert_eq!(s.pop_until(20).map(|(k, e)| (k.time, e)), Some((20, 1)));
        let k = s.push_at(3, 2);
        assert_eq!(k.time, 20, "clamped to now");
        s.advance_to(5);
        assert_eq!(s.now(), 20, "time never moves back");
    }
}
