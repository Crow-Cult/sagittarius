//! `node.toml` (D-90): local settings only. The chain itself is the genesis
//! file, canonical `GenesisConfig` bytes in hex.
//!
//! ```toml
//! data_dir = "data"                # relative paths are relative to this file
//! genesis = "../genesis.hex"
//! consensus_key = "keys/consensus.key"
//! noise_key = "keys/noise.key"
//! listen = "127.0.0.1:26600"
//! api = "127.0.0.1:26700"          # omit to disable the HTTP endpoint
//! log_level = "info"               # error, warn, info, debug, trace
//! log_format = "json"              # json or text
//!
//! [peers]                          # validator ID (hex) = address
//! "5f1c…" = "127.0.0.1:26601"
//!
//! [mempool]                        # optional; defaults from D-86
//! max_txs = 10000
//! ```

use std::collections::BTreeMap;
use std::fmt;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use sagittarius_config::{GenesisConfig, ValidatedGenesis};
use sagittarius_mempool::MempoolLimits;
use sagittarius_types::{Digest, ValidatorId};
use serde::Deserialize;

use crate::api::unhex;

#[derive(Debug)]
pub enum ConfigError {
    Io {
        path: PathBuf,
        error: std::io::Error,
    },
    Toml(String),
    Invalid(String),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, error } => write!(f, "{}: {error}", path.display()),
            Self::Toml(e) | Self::Invalid(e) => write!(f, "node configuration: {e}"),
        }
    }
}

impl std::error::Error for ConfigError {}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LogFormat {
    #[default]
    Json,
    Text,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct MempoolFile {
    max_txs: Option<usize>,
    max_bytes: Option<usize>,
    per_sender: Option<usize>,
    nonce_window: Option<u64>,
    in_flight_views: Option<u64>,
    waiting_views: Option<u64>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct NodeFile {
    data_dir: PathBuf,
    genesis: PathBuf,
    consensus_key: PathBuf,
    noise_key: PathBuf,
    listen: SocketAddr,
    api: Option<SocketAddr>,
    #[serde(default = "default_level")]
    log_level: String,
    #[serde(default)]
    log_format: LogFormat,
    #[serde(default)]
    peers: BTreeMap<String, SocketAddr>,
    mempool: Option<MempoolFile>,
}

fn default_level() -> String {
    "info".into()
}

/// A parsed `node.toml`, with paths resolved against its directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodeConfig {
    pub data_dir: PathBuf,
    pub genesis: PathBuf,
    pub consensus_key: PathBuf,
    pub noise_key: PathBuf,
    pub listen: SocketAddr,
    pub api: Option<SocketAddr>,
    pub log_level: tracing::Level,
    pub log_format: LogFormat,
    pub peers: BTreeMap<ValidatorId, SocketAddr>,
    pub mempool: MempoolLimits,
}

/// A validator ID from its hex form.
pub fn validator_id(hex: &str) -> Option<ValidatorId> {
    let bytes: [u8; 32] = unhex(hex)?.try_into().ok()?;
    Some(ValidatorId::new(Digest::new(bytes)))
}

impl NodeConfig {
    /// Parses `text`; relative paths are resolved against `base`.
    ///
    /// # Errors
    ///
    /// On TOML errors, unknown fields, or invalid values.
    pub fn parse(text: &str, base: &Path) -> Result<Self, ConfigError> {
        let file: NodeFile = toml::from_str(text).map_err(|e| ConfigError::Toml(e.to_string()))?;
        let log_level = file
            .log_level
            .parse()
            .map_err(|_| ConfigError::Invalid(format!("unknown log level {:?}", file.log_level)))?;
        let peers = file
            .peers
            .into_iter()
            .map(|(id, addr)| {
                validator_id(&id).map(|id| (id, addr)).ok_or_else(|| {
                    ConfigError::Invalid(format!("peer {id:?} is not a validator ID"))
                })
            })
            .collect::<Result<_, _>>()?;
        let d = MempoolLimits::DEFAULT;
        let mempool = file.mempool.map_or(d, |m| MempoolLimits {
            max_txs: m.max_txs.unwrap_or(d.max_txs),
            max_bytes: m.max_bytes.unwrap_or(d.max_bytes),
            per_sender: m.per_sender.unwrap_or(d.per_sender),
            nonce_window: m.nonce_window.unwrap_or(d.nonce_window),
            in_flight_views: m.in_flight_views.unwrap_or(d.in_flight_views),
            waiting_views: m.waiting_views.unwrap_or(d.waiting_views),
        });
        let path = |p: PathBuf| if p.is_absolute() { p } else { base.join(p) };
        Ok(Self {
            data_dir: path(file.data_dir),
            genesis: path(file.genesis),
            consensus_key: path(file.consensus_key),
            noise_key: path(file.noise_key),
            listen: file.listen,
            api: file.api,
            log_level,
            log_format: file.log_format,
            peers,
            mempool,
        })
    }

    /// Reads and parses the file at `path`.
    ///
    /// # Errors
    ///
    /// As [`Self::parse`], or if the file cannot be read.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let text = std::fs::read_to_string(path).map_err(|error| ConfigError::Io {
            path: path.to_owned(),
            error,
        })?;
        Self::parse(&text, path.parent().unwrap_or(Path::new(".")))
    }
}

/// Reads a genesis file (canonical bytes in hex) and validates it.
///
/// # Errors
///
/// If the file cannot be read, is not hex, or is not a valid genesis.
pub fn load_genesis(path: &Path) -> Result<ValidatedGenesis, ConfigError> {
    let text = std::fs::read_to_string(path).map_err(|error| ConfigError::Io {
        path: path.to_owned(),
        error,
    })?;
    let bytes = unhex(text.trim())
        .ok_or_else(|| ConfigError::Invalid(format!("{} is not hex", path.display())))?;
    GenesisConfig::from_bytes(&bytes)
        .map_err(|e| ConfigError::Invalid(format!("genesis: {e}")))?
        .validate()
        .map_err(|e| ConfigError::Invalid(format!("genesis: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "0101010101010101010101010101010101010101010101010101010101010101";

    #[test]
    fn a_full_file_parses_and_resolves_paths() {
        let text = format!(
            r#"
            data_dir = "data"
            genesis = "/etc/sagittarius/genesis.hex"
            consensus_key = "keys/consensus.key"
            noise_key = "keys/noise.key"
            listen = "127.0.0.1:26600"
            api = "127.0.0.1:26700"
            log_level = "debug"
            log_format = "text"
            [peers]
            "{ID}" = "127.0.0.1:26601"
            [mempool]
            max_txs = 50
            waiting_views = 500
            "#
        );
        let c = NodeConfig::parse(&text, Path::new("/srv/v0")).unwrap();
        assert_eq!(c.data_dir, Path::new("/srv/v0/data"));
        assert_eq!(c.genesis, Path::new("/etc/sagittarius/genesis.hex"));
        assert_eq!(c.log_level, tracing::Level::DEBUG);
        assert_eq!(c.log_format, LogFormat::Text);
        assert_eq!(c.peers.len(), 1);
        assert_eq!(c.mempool.max_txs, 50);
        assert_eq!(c.mempool.waiting_views, 500);
        assert_eq!(c.mempool.per_sender, MempoolLimits::DEFAULT.per_sender);
    }

    #[test]
    fn defaults_and_errors() {
        let minimal = r#"
            data_dir = "d"
            genesis = "g"
            consensus_key = "c"
            noise_key = "n"
            listen = "127.0.0.1:1"
        "#;
        let c = NodeConfig::parse(minimal, Path::new(".")).unwrap();
        assert_eq!((c.api, c.log_format), (None, LogFormat::Json));
        assert_eq!(c.log_level, tracing::Level::INFO);
        for bad in [
            format!("{minimal}\nsurprise = 1"),
            format!("{minimal}\nlog_level = \"loud\""),
            format!("{minimal}\n[peers]\n\"zz\" = \"127.0.0.1:2\""),
            minimal.replace("listen = \"127.0.0.1:1\"", "listen = \"nowhere\""),
        ] {
            assert!(NodeConfig::parse(&bad, Path::new(".")).is_err(), "{bad}");
        }
    }
}
