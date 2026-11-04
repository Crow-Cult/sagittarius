//! Regression fixtures (D-51): a scenario name, a seed, and whatever
//! parameters the scenario reads, as `key = value` lines. Small, diffable,
//! and free of any serialization framework.

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

const HEADER: &str = "# sagittarius-sim fixture v0";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fixture {
    entries: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FixtureError {
    /// A non-comment line without `=`.
    Syntax {
        line: usize,
    },
    DuplicateKey(String),
    Missing(String),
    Invalid {
        key: String,
        value: String,
    },
    Io(String),
}

impl fmt::Display for FixtureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Syntax { line } => write!(f, "line {line}: expected `key = value`"),
            Self::DuplicateKey(k) => write!(f, "duplicate key `{k}`"),
            Self::Missing(k) => write!(f, "missing key `{k}`"),
            Self::Invalid { key, value } => write!(f, "invalid value `{value}` for `{key}`"),
            Self::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for FixtureError {}

impl Fixture {
    pub fn new(scenario: &str, seed: u64) -> Self {
        let mut f = Self::default();
        f.set("scenario", scenario);
        f.set("seed", seed);
        f
    }

    pub fn set(&mut self, key: &str, value: impl fmt::Display) {
        self.entries.insert(key.to_string(), value.to_string());
    }

    /// Removes `key`; returns its value.
    pub fn remove(&mut self, key: &str) -> Option<String> {
        self.entries.remove(key)
    }

    /// Every key, in order.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().map(String::as_str)
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries.get(key).map(String::as_str)
    }

    pub fn require(&self, key: &str) -> Result<&str, FixtureError> {
        self.get(key)
            .ok_or_else(|| FixtureError::Missing(key.to_string()))
    }

    /// Parses a value with `FromStr`.
    pub fn parse<T: std::str::FromStr>(&self, key: &str) -> Result<T, FixtureError> {
        let value = self.require(key)?;
        value.parse().map_err(|_| FixtureError::Invalid {
            key: key.to_string(),
            value: value.to_string(),
        })
    }

    /// Entries whose key starts with `prefix`, in key order.
    pub fn entries_with_prefix<'a>(
        &'a self,
        prefix: &'a str,
    ) -> impl Iterator<Item = (&'a str, &'a str)> + 'a {
        self.entries
            .range(prefix.to_string()..)
            .take_while(move |(k, _)| k.starts_with(prefix))
            .map(|(k, v)| (k.as_str(), v.as_str()))
    }

    pub fn scenario(&self) -> Result<&str, FixtureError> {
        self.require("scenario")
    }

    pub fn seed(&self) -> Result<u64, FixtureError> {
        self.parse("seed")
    }

    pub fn parse_text(text: &str) -> Result<Self, FixtureError> {
        let mut f = Self::default();
        for (n, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (key, value) = line
                .split_once('=')
                .ok_or(FixtureError::Syntax { line: n + 1 })?;
            let key = key.trim().to_string();
            if f.entries.contains_key(&key) {
                return Err(FixtureError::DuplicateKey(key));
            }
            f.entries.insert(key, value.trim().to_string());
        }
        Ok(f)
    }

    pub fn load(path: &Path) -> Result<Self, FixtureError> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| FixtureError::Io(format!("{}: {e}", path.display())))?;
        Self::parse_text(&text)
    }

    /// Every `*.fixture` file in `dir`, sorted by file name.
    pub fn load_dir(dir: &Path) -> Result<Vec<(String, Self)>, FixtureError> {
        let entries = std::fs::read_dir(dir)
            .map_err(|e| FixtureError::Io(format!("{}: {e}", dir.display())))?;
        let mut paths: Vec<_> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "fixture"))
            .collect();
        paths.sort();
        paths
            .into_iter()
            .map(|p| {
                let name = p
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                Self::load(&p).map(|f| (name, f))
            })
            .collect()
    }
}

impl fmt::Display for Fixture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "{HEADER}")?;
        // Scenario and seed first, then the rest in key order.
        for key in ["scenario", "seed"] {
            if let Some(value) = self.entries.get(key) {
                writeln!(f, "{key} = {value}")?;
            }
        }
        for (key, value) in &self.entries {
            if key != "scenario" && key != "seed" {
                writeln!(f, "{key} = {value}")?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_rejects_malformed_text() {
        let mut f = Fixture::new("healthy", 42);
        f.set("validators", "1,1,1,1");
        f.set("expect", "pass");
        let text = f.to_string();
        assert!(text.starts_with(HEADER));
        assert!(text.lines().nth(1).unwrap().starts_with("scenario"));
        let parsed = Fixture::parse_text(&text).unwrap();
        assert_eq!(parsed, f);
        assert_eq!(parsed.seed(), Ok(42));
        assert_eq!(parsed.scenario(), Ok("healthy"));

        let mut p = Fixture::new("x", 1);
        for key in ["phase.1", "phase.0", "phases", "phase", "pha"] {
            p.set(key, key);
        }
        let keys: Vec<_> = p.entries_with_prefix("phase.").map(|(k, _)| k).collect();
        assert_eq!(keys, ["phase.0", "phase.1"]);

        assert_eq!(
            Fixture::parse_text("seed = 1\nno equals sign"),
            Err(FixtureError::Syntax { line: 2 })
        );
        assert_eq!(
            Fixture::parse_text("seed = 1\nseed = 2"),
            Err(FixtureError::DuplicateKey("seed".into()))
        );
        assert!(matches!(
            Fixture::parse_text("seed = x").unwrap().seed(),
            Err(FixtureError::Invalid { .. })
        ));
        assert_eq!(
            Fixture::default().seed(),
            Err(FixtureError::Missing("seed".into()))
        );
    }
}
