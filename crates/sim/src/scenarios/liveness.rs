//! The liveness bound every scenario checks after GST (D-50).
//!
//! Pipelined commits need three consecutive views with honest leaders
//! (`docs/protocol.md`, liveness argument). With stake-weighted leaders
//! (D-13), each view's leader is honest with probability `p`, the honest
//! share of stake. `K` is the smallest number of views for which the chance
//! of *no* three consecutive honest leaders is below 10⁻⁹. After GST a view
//! lasts at most a full timer plus the timeout certificate's trip, so
//!
//! ```text
//! view_ms  = cap + 2Δ
//! bound_ms = (1 + K) · view_ms      (one view for timers to converge)
//! ```
//!
//! Each honest node that is up must commit a new block within `bound_ms`
//! of GST. The bound is conservative: healthy views take a few `δ`.

use sagittarius_types::Timing;

/// Chance of no three consecutive honest leaders the bound accepts.
pub const MISS: f64 = 1e-9;

/// Leaders the commit rule needs in a row.
pub const RUN: usize = 3;

/// The smallest `K` with `P(no run of RUN honest leaders in K views) < MISS`,
/// for an honest leader share `p` in `(0, 1]`. `None` if `p` is so small that
/// `K` would exceed 10⁶ views.
pub fn views_needed(p: f64) -> Option<u64> {
    if !(p > 0.0 && p <= 1.0) {
        return None;
    }
    // state[j]: probability of no completed run yet, ending in j honest
    // leaders in a row (j < RUN).
    let mut state = [0.0f64; RUN];
    state[0] = 1.0;
    for k in 1..=1_000_000u64 {
        let total: f64 = state.iter().sum();
        let mut next = [0.0f64; RUN];
        next[0] = total * (1.0 - p);
        for j in 1..RUN {
            next[j] = state[j - 1] * p;
        }
        state = next;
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
    views_needed(honest_share).map(|k| (1 + k) * view_ms(timing))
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
        // Cross-check against counting: with p = 1/2 every leader sequence
        // of length K is equally likely, and those without three honest in
        // a row number T(K + 3) (tribonacci, T0 = T1 = 0, T2 = 1).
        let k_half = k(0.5);
        let tribonacci = |n: u64| {
            let (mut a, mut b, mut c) = (0.0f64, 0.0f64, 1.0f64);
            for _ in 0..n {
                (a, b, c) = (b, c, a + b + c);
            }
            c
        };
        let miss = |n: u64| tribonacci(n + 1) / 2f64.powi(i32::try_from(n).unwrap());
        assert!(miss(k_half) < MISS && miss(k_half - 1) >= MISS, "{k_half}");
    }

    #[test]
    fn the_bound_scales_with_the_timer_cap() {
        let fast = Timing {
            delta_ms: 20,
            base_ms: 100,
            cap_ms: 2_000,
        };
        let k = views_needed(0.75).unwrap();
        assert_eq!(bound_ms(&fast, 0.75), Some((1 + k) * 2_040));
        assert_eq!(bound_ms(&Timing::DEFAULT, 0.75), Some((1 + k) * 30_500));
    }
}
