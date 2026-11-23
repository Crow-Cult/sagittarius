//! Bounded collection of verified timeouts (O2).
//!
//! A sender counts at most once per view. Timeouts for the current view are
//! all kept; for views above it, each sender keeps only its highest one. So
//! memory is at most two entries per validator however many future views a
//! Byzantine sender signs, and an honest sender, whose views only rise, never
//! loses a timeout that still matters.

use std::collections::BTreeMap;

use sagittarius_types::{Round, ValidatorSet, VerifiedTimeout};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct ViewTimeouts {
    /// Keyed by canonical sender index, so iteration is in bitmap order.
    by_sender: BTreeMap<usize, VerifiedTimeout>,
    power: u128,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Insert {
    /// Counted; the view's collected power is now `power`.
    Added { power: u128 },
    /// The sender already counts for this view.
    Duplicate,
    /// Below the current view, or below the sender's highest future view.
    Ignored,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TimeoutCollector {
    views: BTreeMap<Round, ViewTimeouts>,
    /// Highest future view each sender (by canonical index) counts toward.
    /// Entries at or below the current view are stale and mean "none".
    future: BTreeMap<usize, Round>,
}

impl TimeoutCollector {
    pub(crate) fn insert(
        &mut self,
        timeout: VerifiedTimeout,
        current_view: Round,
        set: &ValidatorSet,
    ) -> Insert {
        let view = timeout.view();
        let sender = timeout.index();
        let Some(validator) = set.get(sender) else {
            return Insert::Ignored;
        };
        if view < current_view {
            return Insert::Ignored;
        }
        if view > current_view {
            match self.future.get(&sender).copied() {
                Some(previous) if previous > current_view => {
                    if previous > view {
                        return Insert::Ignored;
                    }
                    if previous < view {
                        self.remove(previous, sender, set);
                    }
                }
                _ => {}
            }
            self.future.insert(sender, view);
        }
        let entry = self.views.entry(view).or_default();
        if entry.by_sender.contains_key(&sender) {
            return Insert::Duplicate;
        }
        entry.by_sender.insert(sender, timeout);
        entry.power += u128::from(validator.voting_power().get());
        Insert::Added { power: entry.power }
    }

    /// Timeouts collected for `view`, in canonical sender order.
    pub(crate) fn timeouts(&self, view: Round) -> Vec<VerifiedTimeout> {
        self.views
            .get(&view)
            .map(|v| v.by_sender.values().copied().collect())
            .unwrap_or_default()
    }

    /// Drops every view below `view` (E1 resets collectors below the new view).
    pub(crate) fn advance(&mut self, view: Round) {
        self.views = self.views.split_off(&view);
        self.future.retain(|_, v| *v > view);
    }

    /// Number of buffered timeouts across all views.
    pub(crate) fn len(&self) -> usize {
        self.views.values().map(|v| v.by_sender.len()).sum()
    }

    fn remove(&mut self, view: Round, sender: usize, set: &ValidatorSet) {
        let Some(entry) = self.views.get_mut(&view) else {
            return;
        };
        if entry.by_sender.remove(&sender).is_some() {
            let power = set
                .get(sender)
                .map_or(0, |v| u128::from(v.voting_power().get()));
            entry.power -= power;
        }
        if entry.by_sender.is_empty() {
            self.views.remove(&view);
        }
    }
}
