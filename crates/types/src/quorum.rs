//! Stake-weighted quorum thresholds.
//!
//! The fault assumption is `3B < W` for Byzantine power `B` and total active
//! power `W`, so the largest tolerated `B` is `(W - 1) / 3`.

use std::num::NonZeroU128;

/// Smallest power that certifies a statement: `floor(2W/3) + 1`, computed
/// without overflow as `W - (W - 1) / 3`.
pub const fn quorum_threshold(total: NonZeroU128) -> u128 {
    let w = total.get();
    w - (w - 1) / 3
}

/// Smallest power guaranteed to include an honest validator: `floor(W/3) + 1`.
/// Never sufficient to certify or finalize.
pub const fn weak_quorum_threshold(total: NonZeroU128) -> u128 {
    total.get() / 3 + 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn nz(w: u128) -> NonZeroU128 {
        NonZeroU128::new(w).unwrap()
    }

    #[test]
    fn matches_verification_table() {
        let expected = [
            (1, 1, 1),
            (2, 2, 1),
            (3, 3, 2),
            (4, 3, 2),
            (5, 4, 2),
            (6, 5, 3),
            (7, 5, 3),
        ];
        for (w, quorum, weak) in expected {
            assert_eq!(quorum_threshold(nz(w)), quorum, "quorum for W={w}");
            assert_eq!(weak_quorum_threshold(nz(w)), weak, "weak quorum for W={w}");
        }
    }

    #[test]
    fn no_overflow_at_maximum_total() {
        // u128::MAX = 2^128 − 1 is divisible by 3.
        assert_eq!(u128::MAX % 3, 0);
        let w = nz(u128::MAX);
        assert_eq!(quorum_threshold(w), u128::MAX / 3 * 2 + 1);
        assert_eq!(weak_quorum_threshold(w), u128::MAX / 3 + 1);
        // The largest reachable total: 128 validators at u64::MAX (D-15).
        let largest = 128 * u128::from(u64::MAX);
        assert_eq!(quorum_threshold(nz(largest)), largest * 2 / 3 + 1);
        assert_eq!(weak_quorum_threshold(nz(largest)), largest / 3 + 1);
    }

    proptest! {
        #[test]
        fn equals_two_thirds_plus_one(w in 1..=u128::MAX / 2) {
            prop_assert_eq!(quorum_threshold(nz(w)), 2 * w / 3 + 1);
        }

        #[test]
        fn two_quorums_overlap_in_more_than_byzantine_power(w in 1..=u128::MAX / 2) {
            let q = quorum_threshold(nz(w));
            let max_byzantine = (w - 1) / 3;
            prop_assert!(2 * q - w > max_byzantine);
        }

        #[test]
        fn weak_quorum_exceeds_byzantine_power(w in 1..=u128::MAX) {
            prop_assert!(weak_quorum_threshold(nz(w)) > (w - 1) / 3);
        }
    }
}
