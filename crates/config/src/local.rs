use std::fmt;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::str::FromStr;

/// Per-node settings. None of these are consensus data: two nodes of one
/// network may differ in every field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalSettings {
    /// Directory for the safety journal, block store, and execution state.
    pub data_dir: PathBuf,
    pub listen_addr: SocketAddr,
    pub log_level: LogLevel,
}

impl Default for LocalSettings {
    fn default() -> Self {
        Self {
            data_dir: PathBuf::from("data"),
            listen_addr: SocketAddr::from(([127, 0, 0, 1], 26_600)),
            log_level: LogLevel::Info,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogLevel {
    Error,
    Warn,
    #[default]
    Info,
    Debug,
    Trace,
}

impl LogLevel {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warn => "warn",
            Self::Info => "info",
            Self::Debug => "debug",
            Self::Trace => "trace",
        }
    }
}

impl fmt::Display for LogLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnknownLogLevel(pub String);

impl fmt::Display for UnknownLogLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown log level {:?}", self.0)
    }
}

impl std::error::Error for UnknownLogLevel {}

impl FromStr for LogLevel {
    type Err = UnknownLogLevel;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        [
            Self::Error,
            Self::Warn,
            Self::Info,
            Self::Debug,
            Self::Trace,
        ]
        .into_iter()
        .find(|level| level.as_str().eq_ignore_ascii_case(s))
        .ok_or_else(|| UnknownLogLevel(s.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_levels_parse_case_insensitively() {
        assert_eq!("WARN".parse(), Ok(LogLevel::Warn));
        assert_eq!(LogLevel::Trace.to_string().parse(), Ok(LogLevel::Trace));
        assert_eq!(
            "verbose".parse::<LogLevel>(),
            Err(UnknownLogLevel("verbose".to_owned()))
        );
    }
}
