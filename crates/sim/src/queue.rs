//! A bounded FIFO with explicit overflow (D-58): a push into a full queue is
//! rejected and counted, never silently evicts older items.

use std::collections::VecDeque;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoundedQueue<T> {
    items: VecDeque<T>,
    capacity: usize,
    accepted: u64,
    rejected: u64,
}

impl<T> BoundedQueue<T> {
    pub fn new(capacity: usize) -> Self {
        Self {
            items: VecDeque::new(),
            capacity,
            accepted: 0,
            rejected: 0,
        }
    }

    /// Appends `item`, or hands it back if the queue is full.
    ///
    /// # Errors
    ///
    /// The rejected item, when the queue holds `capacity` items.
    pub fn push(&mut self, item: T) -> Result<(), T> {
        if self.items.len() >= self.capacity {
            self.rejected += 1;
            return Err(item);
        }
        self.accepted += 1;
        self.items.push_back(item);
        Ok(())
    }

    /// Removes items from the front while both limits allow: at most
    /// `max_items`, with sizes summing to at most `max_size`. Stops at the
    /// first item that does not fit, so order is preserved.
    pub fn reap(
        &mut self,
        max_items: usize,
        max_size: usize,
        size: impl Fn(&T) -> usize,
    ) -> Vec<T> {
        let mut out = Vec::new();
        let mut total = 0usize;
        while out.len() < max_items {
            let Some(next) = self.items.front() else {
                break;
            };
            let s = size(next);
            if total.saturating_add(s) > max_size {
                break;
            }
            total += s;
            out.extend(self.items.pop_front());
        }
        out
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn accepted(&self) -> u64 {
        self.accepted
    }

    pub fn rejected(&self) -> u64 {
        self.rejected
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_when_full_and_reaps_in_order_within_limits() {
        let mut q = BoundedQueue::new(3);
        assert_eq!(q.push(5usize), Ok(()));
        assert_eq!(q.push(1), Ok(()));
        assert_eq!(q.push(4), Ok(()));
        assert_eq!(q.push(9), Err(9));
        assert_eq!((q.accepted(), q.rejected(), q.len()), (3, 1, 3));
        // 5 + 1 fits in 7; 4 does not, and nothing behind it is skipped to.
        assert_eq!(q.reap(10, 7, |x| *x), vec![5, 1]);
        assert_eq!(q.reap(0, 100, |x| *x), Vec::<usize>::new());
        assert_eq!(q.push(2), Ok(()));
        assert_eq!(q.reap(1, 100, |x| *x), vec![4]);
        assert_eq!(q.reap(10, 100, |x| *x), vec![2]);
        assert!(q.is_empty());
    }
}
