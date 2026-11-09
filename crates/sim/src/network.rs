//! How messages travel (D-50, D-59). A [`Network`] decides, per message, how
//! many copies arrive and after what delay. [`FixedDelay`] is the trivial
//! model; [`Timeline`] is the fault model: a list of [`Phase`]s with
//! partitions, loss, duplication, and delay ranges (wide ranges reorder),
//! followed by global stabilization (GST), after which every message
//! arrives once with delay in `[1, δ]`.
//!
//! Lane bounds and overflow (D-58) are enforced by the cluster, not here.

use std::fmt;
use std::str::FromStr;

use crate::fixture::{Fixture, FixtureError};
use crate::node::NodeIndex;
use crate::rng::Rng;

pub trait Network<M> {
    /// Delivery delays (ms) for the copies of one message sent `from -> to`
    /// at `now`. Empty means lost; several entries mean duplicated.
    fn route(
        &mut self,
        now: u64,
        from: NodeIndex,
        to: NodeIndex,
        msg: &M,
        rng: &mut Rng,
    ) -> Vec<u64>;
}

impl<M, N: Network<M> + ?Sized> Network<M> for Box<N> {
    fn route(
        &mut self,
        now: u64,
        from: NodeIndex,
        to: NodeIndex,
        msg: &M,
        rng: &mut Rng,
    ) -> Vec<u64> {
        (**self).route(now, from, to, msg, rng)
    }
}

/// Every message arrives exactly once after `delay_ms`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FixedDelay(pub u64);

impl<M> Network<M> for FixedDelay {
    fn route(&mut self, _: u64, _: NodeIndex, _: NodeIndex, _: &M, _: &mut Rng) -> Vec<u64> {
        vec![self.0]
    }
}

/// One stretch of asynchrony: from `from` (inclusive) to `to` (exclusive, or
/// forever when `None`). Written as
/// `0..2000 partition=0,1|2,3 loss=200 dup=50 delay=5..40`; every field but
/// the range is optional.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Phase {
    pub from: u64,
    pub to: Option<u64>,
    /// Groups that can talk only among themselves. Nodes in no group form
    /// one more group together. Empty means fully connected.
    pub groups: Vec<Vec<NodeIndex>>,
    /// Chance (per mille) that a message is lost.
    pub loss: u32,
    /// Chance (per mille) that a delivered message arrives twice.
    pub dup: u32,
    /// Delay range in ms, inclusive; `None` means `[1, δ]`.
    pub delay: Option<(u64, u64)>,
}

impl Phase {
    /// A fully connected, loss-free phase with the timeline's default delay.
    pub fn new(from: u64, to: Option<u64>) -> Self {
        Self {
            from,
            to,
            groups: Vec::new(),
            loss: 0,
            dup: 0,
            delay: None,
        }
    }

    pub fn contains(&self, now: u64) -> bool {
        now >= self.from && self.to.is_none_or(|to| now < to)
    }

    /// Whether `a` and `b` are on opposite sides of this phase's partition.
    pub fn separates(&self, a: NodeIndex, b: NodeIndex) -> bool {
        let group = |n| self.groups.iter().position(|g| g.contains(&n));
        group(a) != group(b)
    }

    fn validate(&self) -> Result<(), String> {
        if self.to.is_some_and(|to| to <= self.from) {
            return Err("empty range".into());
        }
        if self.loss > 1000 || self.dup > 1000 {
            return Err("loss and dup are per mille".into());
        }
        if let Some((lo, hi)) = self.delay
            && (lo == 0 || lo > hi)
        {
            return Err("delay must be a range within 1..".into());
        }
        let mut seen = Vec::new();
        for group in &self.groups {
            if group.is_empty() {
                return Err("empty partition group".into());
            }
            for n in group {
                if seen.contains(n) {
                    return Err(format!("node {n} is in two groups"));
                }
                seen.push(*n);
            }
        }
        Ok(())
    }
}

fn range(s: &str) -> Option<(u64, Option<u64>)> {
    let (lo, hi) = s.split_once("..")?;
    let lo = lo.parse().ok()?;
    let hi = if hi.is_empty() {
        None
    } else {
        Some(hi.parse().ok()?)
    };
    Some((lo, hi))
}

impl FromStr for Phase {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let mut words = s.split_whitespace();
        let first = words.next().ok_or("empty phase")?;
        let (from, to) = range(first).ok_or_else(|| format!("bad range `{first}`"))?;
        let mut phase = Self::new(from, to);
        for word in words {
            let (key, value) = word
                .split_once('=')
                .ok_or_else(|| format!("expected key=value, got `{word}`"))?;
            let bad = || format!("bad {key} `{value}`");
            match key {
                "partition" => {
                    phase.groups = value
                        .split('|')
                        .map(|g| {
                            if g.is_empty() {
                                Ok(Vec::new())
                            } else {
                                g.split(',').map(str::parse).collect::<Result<Vec<_>, _>>()
                            }
                        })
                        .collect::<Result<_, _>>()
                        .map_err(|_| bad())?;
                }
                "loss" => phase.loss = value.parse().map_err(|_| bad())?,
                "dup" => phase.dup = value.parse().map_err(|_| bad())?,
                "delay" => match range(value) {
                    Some((lo, Some(hi))) => phase.delay = Some((lo, hi)),
                    _ => return Err(bad()),
                },
                _ => return Err(format!("unknown field `{key}`")),
            }
        }
        phase.validate()?;
        Ok(phase)
    }
}

impl fmt::Display for Phase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}..", self.from)?;
        if let Some(to) = self.to {
            write!(f, "{to}")?;
        }
        if !self.groups.is_empty() {
            let groups: Vec<String> = self
                .groups
                .iter()
                .map(|g| {
                    g.iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(",")
                })
                .collect();
            write!(f, " partition={}", groups.join("|"))?;
        }
        if self.loss > 0 {
            write!(f, " loss={}", self.loss)?;
        }
        if self.dup > 0 {
            write!(f, " dup={}", self.dup)?;
        }
        if let Some((lo, hi)) = self.delay {
            write!(f, " delay={lo}..{hi}")?;
        }
        Ok(())
    }
}

/// The fault program of one scenario (D-59): phases of asynchrony, then GST.
/// Outside every phase the network is synchronous: no loss, one copy, delay
/// uniform in `[1, δ]`. Where phases overlap, the one listed last applies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Timeline {
    /// Post-GST delay bound `δ` in ms; scenarios check `δ ≤ Δ` (D-50).
    pub delta: u64,
    pub phases: Vec<Phase>,
}

impl Timeline {
    /// No faults at all: synchronous from time 0.
    pub fn synchronous(delta: u64) -> Self {
        Self {
            delta,
            phases: Vec::new(),
        }
    }

    #[must_use]
    pub fn then(mut self, phase: Phase) -> Self {
        self.phases.push(phase);
        self
    }

    /// When the last phase ends; `None` if a phase never ends.
    pub fn gst(&self) -> Option<u64> {
        self.phases
            .iter()
            .try_fold(0, |gst, p| p.to.map(|to| gst.max(to)))
    }

    pub fn active(&self, now: u64) -> Option<&Phase> {
        self.phases.iter().rev().find(|p| p.contains(now))
    }

    /// Reads `delta` and `phase.0`, `phase.1`, ... (in numeric order).
    pub fn from_fixture(fixture: &Fixture) -> Result<Self, FixtureError> {
        let delta: u64 = fixture.parse("delta")?;
        if delta == 0 {
            return Err(FixtureError::Invalid {
                key: "delta".into(),
                value: "0".into(),
            });
        }
        let mut numbered = Vec::new();
        for (key, value) in fixture.entries_with_prefix("phase.") {
            let invalid = || FixtureError::Invalid {
                key: key.to_string(),
                value: value.to_string(),
            };
            let n: u64 = key["phase.".len()..].parse().map_err(|_| invalid())?;
            numbered.push((n, value.parse::<Phase>().map_err(|_| invalid())?));
        }
        numbered.sort_by_key(|(n, _)| *n);
        Ok(Self {
            delta,
            phases: numbered.into_iter().map(|(_, p)| p).collect(),
        })
    }

    /// Writes `delta` and the phases; the inverse of [`Timeline::from_fixture`].
    pub fn write_to(&self, fixture: &mut Fixture) {
        fixture.set("delta", self.delta);
        for (i, phase) in self.phases.iter().enumerate() {
            fixture.set(&format!("phase.{i}"), phase);
        }
    }
}

impl<M> Network<M> for Timeline {
    fn route(
        &mut self,
        now: u64,
        from: NodeIndex,
        to: NodeIndex,
        _: &M,
        rng: &mut Rng,
    ) -> Vec<u64> {
        let Some(phase) = self.active(now) else {
            return vec![rng.range(1, self.delta)];
        };
        if phase.separates(from, to) || rng.chance(phase.loss) {
            return Vec::new();
        }
        let (lo, hi) = phase.delay.unwrap_or((1, self.delta));
        let copies = if rng.chance(phase.dup) { 2 } else { 1 };
        (0..copies).map(|_| rng.range(lo, hi)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phases_round_trip_through_text() {
        for text in [
            "0..2000 partition=0,1|2,3 loss=200 dup=50 delay=5..40",
            "3000.. partition=3",
            "10..20",
        ] {
            let phase: Phase = text.parse().unwrap();
            assert_eq!(phase.to_string(), text);
        }
        for bad in [
            "",
            "5..5",
            "x..3",
            "0..9 loss=1001",
            "0..9 delay=0..4",
            "0..9 delay=5..4",
            "0..9 delay=5..",
            "0..9 partition=0,1|1,2",
            "0..9 partition=0||1",
            "0..9 jitter=4",
            "0..9 loss",
        ] {
            assert!(bad.parse::<Phase>().is_err(), "{bad}");
        }
    }

    #[test]
    fn partitions_group_the_unlisted_nodes_together() {
        let p: Phase = "0..1 partition=3".parse().unwrap();
        assert!(p.separates(3, 0));
        assert!(!p.separates(0, 1));
        let p: Phase = "0..1 partition=0,1|2".parse().unwrap();
        assert!(p.separates(0, 2));
        assert!(p.separates(2, 3));
        assert!(!p.separates(1, 0));
    }

    #[test]
    fn gst_is_the_end_of_the_last_phase() {
        let t = Timeline::synchronous(20)
            .then("0..500 loss=1000".parse().unwrap())
            .then("200..900 partition=0".parse().unwrap());
        assert_eq!(t.gst(), Some(900));
        assert_eq!(Timeline::synchronous(5).gst(), Some(0));
        let open = t.clone().then("950..".parse().unwrap());
        assert_eq!(open.gst(), None);
        // Overlap: the later phase wins.
        assert_eq!(t.active(300).unwrap().loss, 0);
        assert_eq!(t.active(100).unwrap().loss, 1000);
        assert!(t.active(900).is_none());

        let mut f = Fixture::new("x", 1);
        t.write_to(&mut f);
        assert_eq!(Timeline::from_fixture(&f).unwrap(), t);
    }

    #[test]
    fn routes_follow_the_active_phase() {
        let mut t = Timeline::synchronous(10)
            .then("0..100 loss=1000".parse().unwrap())
            .then("100..200 dup=1000 delay=50..60".parse().unwrap())
            .then("200..300 partition=0|1".parse().unwrap());
        let mut rng = Rng::seeded(3);
        let mut route = |now, from, to| Network::<()>::route(&mut t, now, from, to, &(), &mut rng);
        assert!(route(50, 0, 1).is_empty());
        let copies = route(150, 0, 1);
        assert_eq!(copies.len(), 2);
        assert!(copies.iter().all(|d| (50..=60).contains(d)));
        assert!(route(250, 0, 1).is_empty());
        assert_eq!(route(250, 2, 3).len(), 1);
        for _ in 0..200 {
            let after = route(300, 0, 1);
            assert_eq!(after.len(), 1);
            assert!((1..=10).contains(&after[0]));
        }
    }
}
