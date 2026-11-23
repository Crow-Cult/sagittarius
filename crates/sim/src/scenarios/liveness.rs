//! The liveness bound every scenario checks after GST (D-50, D-70, D-101).
//!
//! Leader reputation (D-102 to D-104) keeps this argument: a view entered
//! by timeout certificate has its D-13 leader, and an on-track view keeps
//! its D-13 leader whenever that validator is active, so only the views of
//! inactive validators change hands. Once every honest validator that is up
//! is active again, each view's leader is honest with probability at least
//! `p`. That takes at most [`WINDOW`] views after GST: every honest
//! on-track leader puts the votes it collected, and waits up to Δ for those
//! of validators about to drop out, into its QC (D-103). The bound adds
//! those views (D-105).
//!
//! A pipelined commit of the block proposed in view `v` needs `v` and
//! `v + 1` to have honest leaders (the block and its child, in consecutive
//! views) and the child's QC to form. With votes going to the leaders of the
//! next two views (D-98), that QC forms if either the leader of `v + 2` or
//! that of `v + 3` is honest. So a commit needs the leader pattern
//! `H H H` or `H H F H` somewhere. With stake-weighted leaders (D-13), each
//! view's leader is honest with probability `p`, the honest share of stake.
//! `K` is the smallest number of views for which the chance of *neither*
//! pattern is below 10⁻⁹. After GST a view lasts at most a full timer plus
//! the timeout certificate's trip, so
//!
//! ```text
//! view_ms  = cap + 2Δ
//! bound_ms = (1 + W + K) · view_ms  (one view for timers to converge,
//!                                     W for activity, D-105)
//! ```
//!
//! Each honest node that is up must commit a new block within `bound_ms`
//! of GST. The bound is conservative: healthy views take a few `δ`.

use sagittarius_consensus::WINDOW;
use sagittarius_types::Timing;

/// Chance of no committing leader pattern the bound accepts.
pub const MISS: f64 = 1e-9;

/// The smallest `K` with `P(no H H H and no H H F H in K views) < MISS`, for
/// an honest leader share `p` in `(0, 1]`. `None` if `p` is so small that
/// `K` would exceed 10⁶ views.
pub fn views_needed(p: f64) -> Option<u64> {
    if !(p > 0.0 && p <= 1.0) {
        return None;
    }
    // Probability of no pattern yet, by the suffix that could still start
    // one: nothing useful, `H`, `H H`, `H H F`.
    let mut state = [1.0f64, 0.0, 0.0, 0.0];
    let q = 1.0 - p;
    for k in 1..=1_000_000u64 {
        let [none, h, hh, hhf] = state;
        state = [(none + h + hhf) * q, none * p, h * p, hh * q];
        // `hh · p` and `hhf · p` completed a pattern and left.
        if state.iter().sum::<f64>() < MISS {
            return Some(k);
        }
    }
    None
}

/// Upper bound on one view after GST.
pub fn view_ms(timing: &Timing) -> u64 {
    timing.cap_ms + 2 * timing.delta_ms
}

/// Time after GST within which every honest node must commit.
pub fn bound_ms(timing: &Timing, honest_share: f64) -> Option<u64> {
    views_needed(honest_share).map(|k| (1 + WINDOW + k) * view_ms(timing))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn k_matches_the_closed_cases_and_grows_as_honesty_falls() {
        // All honest: three views always contain a run.
        assert_eq!(views_needed(1.0), Some(3));
        let k = |p| views_needed(p).unwrap();
        assert!(k(0.9) < k(0.75) && k(0.75) < k(0.67));
        assert_eq!(views_needed(0.0), None);
        assert_eq!(views_needed(f64::NAN), None);
    }

    /// The automaton against brute force: with p = 1/2 every leader
    /// sequence of length n is equally likely; count those without either
    /// committing pattern.
    #[test]
    fn the_automaton_counts_sequences_without_a_committing_pattern() {
        let without = |n: u32| {
            (0u32..1 << n)
                .filter(|bits| {
                    let h = |i: u32| bits >> i & 1 == 1;
                    !(0..n).any(|i| {
                        (i + 2 < n && h(i) && h(i + 1) && h(i + 2))
                            || (i + 3 < n && h(i) && h(i + 1) && !h(i + 2) && h(i + 3))
                    })
                })
                .count()
        };
        for n in 1..=16u32 {
            // The automaton's survival probability after n views.
            let mut state = [1.0f64, 0.0, 0.0, 0.0];
            for _ in 0..n {
                let [none, h, hh, hhf] = state;
                state = [(none + h + hhf) * 0.5, none * 0.5, h * 0.5, hh * 0.5];
            }
            let expected = f64::from(u32::try_from(without(n)).unwrap()) / f64::from(1u32 << n);
            assert!(
                (state.iter().sum::<f64>() - expected).abs() < 1e-12,
                "n = {n}"
            );
        }
    }

    #[test]
    fn the_bound_scales_with_the_timer_cap() {
        let fast = Timing {
            delta_ms: 20,
            base_ms: 100,
            cap_ms: 2_000,
        };
        let k = views_needed(0.75).unwrap();
        assert_eq!(bound_ms(&fast, 0.75), Some((1 + WINDOW + k) * 2_040));
        assert_eq!(
            bound_ms(&Timing::DEFAULT, 0.75),
            Some((1 + WINDOW + k) * 30_500)
        );
    }
}
