//! View timer and leader wait durations (protocol "View timer", D-14, D-22).
//!
//! Everything here is integer arithmetic on milliseconds. Durations are
//! requests to the runtime's scheduler; nothing reads a clock.

use sagittarius_types::{Round, Timing, TimingError};

/// Genesis timing that passed [`Timing::validate`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ViewTiming(Timing);

impl ViewTiming {
    pub fn new(timing: Timing) -> Result<Self, TimingError> {
        timing.validate()?;
        Ok(Self(timing))
    }

    pub fn timing(&self) -> &Timing {
        &self.0
    }

    /// `k = view - high_qc_view - 1`, saturating at zero: the number of views
    /// since the last observed certificate, not counting the view it entered.
    pub fn backoff_exponent(view: Round, high_qc_view: Round) -> u64 {
        view.get()
            .saturating_sub(high_qc_view.get())
            .saturating_sub(1)
    }

    /// `d_k`, with `d_0 = base` and `d_{j+1} = min(d_j · 3 / 2, cap)`.
    ///
    /// Stops iterating once the cap (or a fixed point) is reached, so any `k`
    /// costs at most the number of steps from `base` to `cap`: about 110 for
    /// the widest valid range, 9 for the defaults.
    pub fn timer_ms(&self, k: u64) -> u64 {
        self.durations(k).last().unwrap_or(self.0.base_ms)
    }

    /// `max(2Δ, d_k / 3)`: how long a leader that entered by timeout
    /// certificate waits for `NewView` messages before proposing (P1).
    pub fn leader_wait_ms(&self, k: u64) -> u64 {
        self.wait_for(self.timer_ms(k))
    }

    /// Every value `leader_wait_ms(j)` takes for `j` in `0..=k`, ascending and
    /// without repeats. Its last element is `leader_wait_ms(k)`.
    ///
    /// The leader's wait only shrinks while it waits (a rising `high_qc` lowers
    /// `k`), so it is always one of these values. Arming one timer per value
    /// at view entry lets the leader tell whether a shortened deadline has
    /// already passed without reading a clock (P1a).
    pub fn leader_wait_ladder(&self, k: u64) -> Vec<u64> {
        let mut ladder: Vec<u64> = Vec::new();
        for d in self.durations(k) {
            let wait = self.wait_for(d);
            if ladder.last() != Some(&wait) {
                ladder.push(wait);
            }
        }
        ladder
    }

    fn wait_for(&self, timer_ms: u64) -> u64 {
        self.0.delta_ms.saturating_mul(2).max(timer_ms / 3)
    }

    /// `d_0, d_1, ..., d_min(k, s)` where `d_s` is the first value equal to
    /// the cap (or to its predecessor). Never empty.
    fn durations(&self, k: u64) -> impl Iterator<Item = u64> + '_ {
        let cap = self.0.cap_ms;
        let mut next = Some(self.0.base_ms.min(cap));
        let mut remaining = k;
        std::iter::from_fn(move || {
            let current = next?;
            // floor(3d / 2) = d + floor(d / 2), which cannot overflow before the cap.
            let grown = current.saturating_add(current / 2).min(cap);
            next = if remaining == 0 || grown == current {
                None
            } else {
                remaining -= 1;
                Some(grown)
            };
            Some(current)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timing(delta_ms: u64, base_ms: u64, cap_ms: u64) -> ViewTiming {
        ViewTiming::new(Timing {
            delta_ms,
            base_ms,
            cap_ms,
        })
        .unwrap()
    }

    #[test]
    fn invalid_timing_is_rejected() {
        let bad = Timing {
            delta_ms: 250,
            base_ms: 999,
            cap_ms: 30_000,
        };
        assert_eq!(ViewTiming::new(bad), Err(bad.validate().unwrap_err()));
    }

    #[test]
    fn grows_by_one_and_a_half_until_the_cap() {
        let t = ViewTiming::new(Timing::DEFAULT).unwrap();
        let expected = [
            1000, 1500, 2250, 3375, 5062, 7593, 11_389, 17_083, 25_624, 30_000, 30_000,
        ];
        for (k, &d) in expected.iter().enumerate() {
            assert_eq!(t.timer_ms(k as u64), d, "d_{k}");
        }
    }

    #[test]
    fn recurrence_is_applied_to_the_previous_value() {
        // Integer rounding compounds: d_k is not base · 1.5^k rounded once.
        let t = timing(1, 5, 1000);
        let mut d = 5u64;
        for k in 0..20 {
            assert_eq!(t.timer_ms(k), d);
            d = (d * 3 / 2).min(1000);
        }
    }

    #[test]
    fn huge_k_saturates_at_the_cap() {
        let t = ViewTiming::new(Timing::DEFAULT).unwrap();
        assert_eq!(t.timer_ms(u64::MAX), 30_000);
        let widest = timing(1, 4, u64::MAX);
        assert_eq!(widest.timer_ms(u64::MAX), u64::MAX);
        assert!(widest.leader_wait_ladder(u64::MAX).len() < 120);
        let flat = timing(1, 4, 4);
        assert_eq!(flat.timer_ms(u64::MAX), 4);
        assert_eq!(flat.leader_wait_ladder(u64::MAX), vec![2]);
    }

    #[test]
    fn backoff_exponent_counts_views_since_the_last_certificate() {
        let k = |v, q| ViewTiming::backoff_exponent(Round::new(v), Round::new(q));
        assert_eq!(k(1, 0), 0);
        assert_eq!(k(8, 7), 0);
        assert_eq!(k(8, 6), 1);
        assert_eq!(k(8, 0), 7);
        assert_eq!(k(3, 9), 0);
        assert_eq!(k(u64::MAX, 0), u64::MAX - 1);
    }

    #[test]
    fn leader_wait_is_the_larger_of_two_delta_and_a_third_of_the_timer() {
        let t = ViewTiming::new(Timing::DEFAULT).unwrap();
        // d_0 / 3 = 333 and d_1 / 3 = 500 do not exceed 2Δ = 500.
        assert_eq!(t.leader_wait_ms(0), 500);
        assert_eq!(t.leader_wait_ms(1), 500);
        assert_eq!(t.leader_wait_ms(2), 750);
        assert_eq!(t.leader_wait_ms(9), 10_000);
        assert_eq!(t.leader_wait_ms(u64::MAX), 10_000);
        assert_eq!(
            t.leader_wait_ladder(u64::MAX),
            vec![500, 750, 1125, 1687, 2531, 3796, 5694, 8541, 10_000]
        );
        assert_eq!(t.leader_wait_ladder(0), vec![500]);
        assert_eq!(t.leader_wait_ladder(2), vec![500, 750]);
    }

    proptest::proptest! {
        #[test]
        fn ladder_ends_at_the_wait_and_contains_every_shorter_wait(
            delta in 1u64..1000,
            extra in 0u64..10_000,
            spread in 0u64..1_000_000,
            k in 0u64..64,
        ) {
            let base = delta * 4 + extra;
            let t = timing(delta, base, base + spread);
            let ladder = t.leader_wait_ladder(k);
            proptest::prop_assert_eq!(ladder.last().copied(), Some(t.leader_wait_ms(k)));
            proptest::prop_assert!(ladder.windows(2).all(|w| w[0] < w[1]));
            for j in 0..=k {
                proptest::prop_assert!(ladder.contains(&t.leader_wait_ms(j)));
                proptest::prop_assert!(t.timer_ms(j) <= t.timer_ms(k));
                proptest::prop_assert!(t.timer_ms(j) <= base + spread);
            }
        }
    }
}
