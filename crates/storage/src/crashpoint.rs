//! Named crash points (D-81).
//!
//! With the `faults` feature, every call to [`hit`] counts, and the process
//! aborts at the hit numbered by the `SAGITTARIUS_CRASH_AT` environment
//! variable (1-based). Crash tests run a workload in a child process once
//! unarmed to count the hits, then once per hit. Without the feature, [`hit`]
//! compiles to nothing.

#[cfg(feature = "faults")]
mod armed {
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU64, Ordering};

    pub(super) static HITS: AtomicU64 = AtomicU64::new(0);
    static TARGET: OnceLock<Option<u64>> = OnceLock::new();

    pub(super) fn hit(name: &'static str) {
        let n = HITS.fetch_add(1, Ordering::SeqCst) + 1;
        let target = TARGET.get_or_init(|| {
            std::env::var("SAGITTARIUS_CRASH_AT")
                .ok()
                .and_then(|v| v.parse().ok())
        });
        if *target == Some(n) {
            eprintln!("crash point {n}: {name}");
            std::process::abort();
        }
    }
}

/// Marks a point where a crash test may kill the process.
#[inline]
pub(crate) fn hit(name: &'static str) {
    #[cfg(feature = "faults")]
    armed::hit(name);
    #[cfg(not(feature = "faults"))]
    let _ = name;
}

/// How many crash points this process has passed.
#[cfg(feature = "faults")]
pub fn hits() -> u64 {
    armed::HITS.load(std::sync::atomic::Ordering::SeqCst)
}
