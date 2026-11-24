//! E8.2 (D-204): what the commitment version 2 tree costs, beside the
//! `LtHash16` accumulator it sits next to.
//!
//!     cargo test -p sagittarius-execution --release --test tree_cost -- --ignored --nocapture
//!
//! For trees of 10,000 to 1,000,000 elements of the order book's sizes
//! (balances of 53 bytes, orders of 68): a block of 1,000 changed elements
//! (updates, inserts and removals), per changed element, against the
//! accumulator's remove and add for the same changes; a full build, as a
//! restore does; resident memory per element (Linux only); and the length
//! of proofs. Ignored by default: a debug build or a busy runner says
//! nothing about cost.

// A cost measurement times itself; the tree never reads a clock (D-185).
#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    clippy::cast_precision_loss,
    clippy::float_arithmetic
)]

use std::time::Instant;

use sagittarius_crypto::Blake3Hasher;
use sagittarius_execution::{LtHash16, StateTree};

const H: Blake3Hasher = Blake3Hasher;
const CHANGES: u64 = 1_000;
const BLOCKS: u64 = 20;

/// A key of 37 bytes and an element of 53 (a balance) or 68 (an order).
fn element(i: u64, version: u64) -> (Vec<u8>, Vec<u8>) {
    let mut key = vec![0x02];
    key.extend_from_slice(&i.to_be_bytes());
    key.resize(37, 0xAB);
    let mut element = key.clone();
    element.extend_from_slice(&version.to_be_bytes());
    element.resize(if i.is_multiple_of(2) { 53 } else { 68 }, 0);
    (key, element)
}

/// A key, its element before and its element after.
type Change = (Vec<u8>, Option<Vec<u8>>, Option<Vec<u8>>);

fn resident_bytes() -> Option<u64> {
    let statm = std::fs::read_to_string("/proc/self/statm").ok()?;
    let pages: u64 = statm.split_whitespace().nth(1)?.parse().ok()?;
    Some(pages * 4_096)
}

#[test]
#[ignore = "release-mode cost measurement (E8.2)"]
fn tree_cost_per_changed_element_build_and_memory() {
    println!(
        "| elements | build | tree µs per change | accumulator µs per change | MiB per 1M elements | median proof siblings |"
    );
    println!("|---:|---:|---:|---:|---:|---:|");
    for n in [10_000u64, 100_000, 1_000_000] {
        // Memory: the tree grown in chunks, so no list of all elements is
        // resident beside it.
        let before = resident_bytes();
        let mut tree = StateTree::new();
        for chunk in (0..n).step_by(10_000) {
            let elements: Vec<(Vec<u8>, Vec<u8>)> = (chunk..(chunk + 10_000).min(n))
                .map(|i| element(i, 0))
                .collect();
            tree.apply(
                &H,
                elements
                    .iter()
                    .map(|(k, e)| (k.as_slice(), Some(e.as_slice()))),
            );
        }
        let after = resident_bytes();
        assert_eq!(tree.len(), n);
        // A full build, as a restore does, to the same root.
        let build = {
            let elements: Vec<(Vec<u8>, Vec<u8>)> = (0..n).map(|i| element(i, 0)).collect();
            let start = Instant::now();
            let built = StateTree::build(
                &H,
                elements.iter().map(|(k, e)| (k.as_slice(), e.as_slice())),
            );
            let seconds = start.elapsed().as_secs_f64();
            assert_eq!(built.root(), tree.root());
            seconds
        };

        let mut acc = LtHash16::default();
        let mut tree_time = 0.0;
        let mut acc_time = 0.0;
        let mut next = n;
        for b in 1..=BLOCKS {
            // 80% updates, 10% inserts, 10% removals, spread over the keys.
            let changes: Vec<Change> = (0..CHANGES)
                .map(|c| {
                    let i = (c * 7_919 + b * 104_729) % n;
                    match c % 10 {
                        0 => {
                            next += 1;
                            let (k, e) = element(next, b);
                            (k, None, Some(e))
                        }
                        1 => {
                            let (k, e) = element(i, 0);
                            (k, Some(e), None)
                        }
                        _ => {
                            let (k, old) = element(i, 0);
                            (k, Some(old), Some(element(i, b).1))
                        }
                    }
                })
                .collect();
            let mut unique = std::collections::BTreeMap::new();
            for (k, old, new) in &changes {
                unique.insert(k.as_slice(), (old.as_deref(), new.as_deref()));
            }
            let start = Instant::now();
            tree.apply(&H, unique.iter().map(|(k, (_, new))| (*k, *new)));
            tree_time += start.elapsed().as_secs_f64();
            let start = Instant::now();
            for (old, new) in unique.values() {
                if let Some(old) = old {
                    acc.remove(&H, old);
                }
                if let Some(new) = new {
                    acc.add(&H, new);
                }
            }
            acc_time += start.elapsed().as_secs_f64();
        }
        let per = (BLOCKS * CHANGES) as f64;
        let mut depths: Vec<usize> = (0..1_001)
            .map(|i| {
                tree.prove(&H, &element(i * (n / 1_001), 0).0)
                    .siblings
                    .len()
            })
            .collect();
        depths.sort_unstable();
        let memory = match (before, after) {
            (Some(b), Some(a)) => format!(
                "{:.0}",
                a.saturating_sub(b) as f64 / n as f64 * 1e6 / 1_048_576.0
            ),
            _ => "n/a".into(),
        };
        println!(
            "| {n} | {:.0} ms | {:.2} | {:.2} | {memory} | {} |",
            build * 1e3,
            tree_time / per * 1e6,
            acc_time / per * 1e6,
            depths[depths.len() / 2],
        );
    }
}
