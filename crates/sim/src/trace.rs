//! Trace recording (D-51): every delivered event extends a BLAKE3 digest
//! chain over (time, node, input, effects). Two runs of one scenario and seed
//! must produce the same chain; the first differing step is where they
//! diverged.

use std::fmt;

const CONTEXT: &str = "sagittarius sim trace v0";

pub type Digest = [u8; 32];

/// One recorded step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub index: u64,
    pub time: u64,
    pub node: usize,
    /// Chain value after this step.
    pub digest: Digest,
    /// A short description of the input, for divergence reports.
    pub label: String,
}

/// Where two traces first differ.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Divergence {
    pub index: u64,
    pub left: Option<Step>,
    pub right: Option<Step>,
}

impl fmt::Display for Divergence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let side = |s: &Option<Step>| {
            s.as_ref().map_or_else(
                || "end of trace".to_string(),
                |s| format!("t={} node={} {}", s.time, s.node, s.label),
            )
        };
        write!(
            f,
            "traces diverge at step {}: {} vs {}",
            self.index,
            side(&self.left),
            side(&self.right)
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trace {
    head: Digest,
    steps: Vec<Step>,
    /// Keep every step (for divergence reports), or only the running head.
    keep_steps: bool,
    count: u64,
}

impl Default for Trace {
    fn default() -> Self {
        Self::new(true)
    }
}

impl Trace {
    pub fn new(keep_steps: bool) -> Self {
        Self {
            head: [0; 32],
            steps: Vec::new(),
            keep_steps,
            count: 0,
        }
    }

    /// Extends the chain with one delivered event.
    pub fn extend(&mut self, time: u64, node: usize, input: &str, effects: &[u8]) {
        let mut hasher = blake3::Hasher::new_derive_key(CONTEXT);
        hasher.update(&self.head);
        hasher.update(&time.to_be_bytes());
        hasher.update(&(node as u64).to_be_bytes());
        hasher.update(&(input.len() as u64).to_be_bytes());
        hasher.update(input.as_bytes());
        hasher.update(&(effects.len() as u64).to_be_bytes());
        hasher.update(effects);
        self.head = *hasher.finalize().as_bytes();
        if self.keep_steps {
            let label: String = input.chars().take(80).collect();
            self.steps.push(Step {
                index: self.count,
                time,
                node,
                digest: self.head,
                label,
            });
        }
        self.count += 1;
    }

    /// The chain value after the last step; equal heads mean equal runs.
    pub fn head(&self) -> Digest {
        self.head
    }

    pub fn len(&self) -> u64 {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    /// The first step at which two recorded traces differ, or `None` if they
    /// are identical. Both must keep their steps.
    pub fn first_divergence(&self, other: &Self) -> Option<Divergence> {
        if self.head == other.head && self.count == other.count {
            return None;
        }
        let n = self.steps.len().max(other.steps.len());
        (0..n)
            .find(|&i| self.steps.get(i).map(|s| s.digest) != other.steps.get(i).map(|s| s.digest))
            .map(|i| Divergence {
                index: i as u64,
                left: self.steps.get(i).cloned(),
                right: other.steps.get(i).cloned(),
            })
    }

    /// The head as lowercase hex.
    pub fn head_hex(&self) -> String {
        use std::fmt::Write;
        self.head
            .iter()
            .fold(String::with_capacity(64), |mut out, b| {
                let _ = write!(out, "{b:02x}");
                out
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equal_inputs_give_equal_chains_and_any_change_is_located() {
        let run = |tweak: Option<usize>| {
            let mut t = Trace::new(true);
            for i in 0..10u64 {
                let effects = if tweak == Some(usize::try_from(i).unwrap()) {
                    b"different".to_vec()
                } else {
                    i.to_be_bytes().to_vec()
                };
                t.extend(i * 3, usize::try_from(i % 4).unwrap(), "input", &effects);
            }
            t
        };
        assert_eq!(run(None), run(None));
        assert_eq!(run(None).first_divergence(&run(None)), None);
        let d = run(None).first_divergence(&run(Some(6))).unwrap();
        assert_eq!(d.index, 6);
        assert_eq!(d.left.unwrap().time, 18);

        let mut shorter = Trace::new(true);
        shorter.extend(0, 0, "input", &0u64.to_be_bytes());
        let d = shorter.first_divergence(&run(None)).unwrap();
        assert_eq!(d.index, 1);
        assert!(d.left.is_none());
        assert!(d.to_string().contains("end of trace"));
    }

    #[test]
    fn length_prefixes_keep_fields_apart() {
        let mut a = Trace::new(false);
        let mut b = Trace::new(false);
        a.extend(1, 0, "ab", b"c");
        b.extend(1, 0, "a", b"bc");
        assert_ne!(a.head(), b.head());
    }
}
