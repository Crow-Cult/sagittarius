//! Shrinking a failing fixture (E3.5) before it is saved as a regression.
//!
//! Greedy one-step reduction over the fixture's text, repeated until no
//! step keeps the failure:
//!
//! 1. drop a whole fault: a `phase.N`, `byzantine.N`, or `crash.N` entry,
//!    the `twins`, the clients, or the `lanes` bound;
//! 2. drop one word of a phase or Byzantine program (never a phase's range);
//! 3. halve a phase or a crash (its end moves towards its start);
//! 4. halve the target `height`.
//!
//! `fails` decides what counts as the same failure; a fixture that no longer
//! parses or runs should make it return `false`. Each candidate is a fresh
//! deterministic run, so the result replays exactly.

use crate::fixture::Fixture;

/// Keys that configure clients, removed together.
const CLIENT_KEYS: [&str; 9] = [
    "clients",
    "submit_ms",
    "stale",
    "gapped",
    "invalid",
    "malformed",
    "duplicate",
    "resync_ms",
    "submit_until_ms",
];

/// The smallest fixture reachable from `fixture` by the steps above for
/// which `fails` still holds, and the number of candidates tried.
pub fn minimize(fixture: &Fixture, mut fails: impl FnMut(&Fixture) -> bool) -> (Fixture, usize) {
    let mut best = fixture.clone();
    let mut tried = 0;
    'outer: loop {
        for candidate in candidates(&best) {
            tried += 1;
            if fails(&candidate) {
                best = candidate;
                continue 'outer;
            }
        }
        return (best, tried);
    }
}

fn candidates(f: &Fixture) -> Vec<Fixture> {
    let keys: Vec<String> = f.keys().map(str::to_string).collect();
    let mut out = Vec::new();
    let without = |keys: &[&str]| {
        let mut c = f.clone();
        for k in keys {
            c.remove(k);
        }
        c
    };
    // 1. Whole faults.
    for key in &keys {
        if ["phase.", "byzantine.", "crash."]
            .iter()
            .any(|p| key.starts_with(p))
        {
            out.push(without(&[key.as_str()]));
        }
    }
    for key in ["twins", "lanes"] {
        if f.get(key).is_some() {
            out.push(without(&[key]));
        }
    }
    if f.get("clients").is_some() {
        out.push(without(&CLIENT_KEYS));
    }
    // 2. Single words.
    for key in &keys {
        let protected = if key.starts_with("phase.") {
            1
        } else if key.starts_with("byzantine.") {
            0
        } else {
            continue;
        };
        let words: Vec<&str> = f.get(key).unwrap_or("").split_whitespace().collect();
        if words.len() <= protected + usize::from(protected == 0) {
            continue;
        }
        for skip in protected..words.len() {
            let value: Vec<&str> = words
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != skip)
                .map(|(_, w)| *w)
                .collect();
            let mut c = f.clone();
            c.set(key, value.join(" "));
            out.push(c);
        }
    }
    // 3. Shorter phases and crashes.
    for key in &keys {
        let Some(value) = f.get(key) else { continue };
        let shorter = if key.starts_with("phase.") {
            let (range, rest) = value.split_once(' ').unwrap_or((value, ""));
            halve(range).map(|r| format!("{r} {rest}").trim().to_string())
        } else if key.starts_with("crash.") {
            value
                .split_once('@')
                .and_then(|(node, range)| halve(range).map(|r| format!("{node}@{r}")))
        } else {
            None
        };
        if let Some(value) = shorter {
            let mut c = f.clone();
            c.set(key, value);
            out.push(c);
        }
    }
    // 4. A lower target.
    if let Some(h) = f.get("height").and_then(|h| h.parse::<u64>().ok())
        && h > 1
    {
        let mut c = f.clone();
        c.set("height", h / 2);
        out.push(c);
    }
    out
}

/// `a..b` to `a..(a + (b - a) / 2)`, if that is still a non-empty range.
fn halve(range: &str) -> Option<String> {
    let (a, b) = range.split_once("..")?;
    let (a, b): (u64, u64) = (a.parse().ok()?, b.parse().ok()?);
    let mid = a + (b - a) / 2;
    (mid > a && mid < b).then(|| format!("{a}..{mid}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shrinks_to_the_fault_that_matters() {
        let mut f = Fixture::new("network", 1);
        f.set("height", 40);
        f.set("phase.0", "0..1000 loss=100 dup=50");
        f.set("phase.1", "1000..3000 partition=0|1,2,3 loss=200");
        f.set("phase.2", "3000..4000 delay=1..50");
        f.set("byzantine.1", "withhold=votes replay=300 corrupt=100");
        f.set("crash.0", "2@100..900");
        f.set("twins", "0");
        f.set("clients", 4);
        f.set("submit_ms", "5..20");
        // Fails while some phase partitions for at least 200 ms, some node
        // replays, and the target is at least 5.
        let fails = |f: &Fixture| {
            let partitioned = f.entries_with_prefix("phase.").any(|(_, v)| {
                let (range, rest) = v.split_once(' ').unwrap_or((v, ""));
                let (a, b) = range.split_once("..").unwrap();
                let long = b.parse::<u64>().unwrap() - a.parse::<u64>().unwrap() >= 200;
                long && rest.contains("partition=")
            });
            let replays = f
                .entries_with_prefix("byzantine.")
                .any(|(_, v)| v.contains("replay="));
            let high = f.parse::<u64>("height").is_ok_and(|h| h >= 5);
            partitioned && replays && high
        };
        assert!(fails(&f));
        let (small, tried) = minimize(&f, fails);
        assert!(fails(&small));
        let keys: Vec<&str> = small.keys().collect();
        assert_eq!(
            keys,
            ["byzantine.1", "height", "phase.1", "scenario", "seed"]
        );
        assert_eq!(small.get("byzantine.1"), Some("replay=300"));
        assert_eq!(small.get("phase.1"), Some("1000..1250 partition=0|1,2,3"));
        assert_eq!(small.get("height"), Some("5"));
        assert!(tried > 10);
        // Nothing to remove from a fixture that is already minimal.
        let (again, _) = minimize(&small, fails);
        assert_eq!(again, small);
    }

    #[test]
    fn halving_keeps_ranges_non_empty() {
        assert_eq!(halve("0..10").as_deref(), Some("0..5"));
        assert_eq!(halve("7..9").as_deref(), Some("7..8"));
        assert_eq!(halve("7..8"), None);
        assert_eq!(halve("7.."), None);
    }
}
