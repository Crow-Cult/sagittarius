//! The node's data directory (D-78): an exclusive lock and a manifest.
//!
//! Two processes must never sign from one journal, and a directory made for
//! one chain must never serve another, so opening takes an OS lock on
//! `LOCK` (released when the process exits, even by a crash) and checks
//! `MANIFEST`, which names the format and the protocol context:
//!
//! ```text
//! sagittarius data v0
//! chain <chain ID, 64 hex digits>
//! protocol <protocol version>
//! ```

use std::fmt::{self, Write as _};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use sagittarius_types::{DecodeError, Encode, ProtocolContext};

use crate::crashpoint;
use crate::disk::{OsDisk, sync_dir};
use crate::journal::{Journal, JournalError};

const LOCK_FILE: &str = "LOCK";
const MANIFEST_FILE: &str = "MANIFEST";
const MANIFEST_TMP: &str = "MANIFEST.tmp";
const FORMAT_LINE: &str = "sagittarius data v0";
pub const BLOCKS_FILE: &str = "blocks.redb";

#[derive(Debug)]
pub enum DirError {
    Io(io::Error),
    /// Another process holds the directory.
    Locked(PathBuf),
    /// The manifest names another chain or protocol version.
    WrongChain {
        expected: String,
        found: String,
    },
    /// The manifest is not one this version writes.
    Format(String),
}

impl fmt::Display for DirError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "data directory i/o: {e}"),
            Self::Locked(p) => write!(f, "{} is in use by another process", p.display()),
            Self::WrongChain { expected, found } => {
                write!(f, "data directory is for {found}, not {expected}")
            }
            Self::Format(m) => write!(f, "unknown data directory format: {m:?}"),
        }
    }
}

impl std::error::Error for DirError {}

impl From<io::Error> for DirError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

/// The manifest text for `context`.
pub fn manifest(context: &ProtocolContext) -> String {
    let chain =
        context
            .chain_id()
            .as_bytes()
            .iter()
            .fold(String::with_capacity(64), |mut out, b| {
                let _ = write!(out, "{b:02x}");
                out
            });
    format!(
        "{FORMAT_LINE}\nchain {chain}\nprotocol {}\n",
        context.protocol_version()
    )
}

/// An open, locked data directory.
#[derive(Debug)]
pub struct DataDir {
    path: PathBuf,
    // Held for the life of the value; the OS releases it on exit.
    _lock: File,
}

impl DataDir {
    /// Opens `path` for `context`, creating it and its manifest if absent.
    ///
    /// # Errors
    ///
    /// If another process holds it, it belongs to another chain or format,
    /// or on I/O failure.
    pub fn open(path: &Path, context: &ProtocolContext) -> Result<Self, DirError> {
        if !path.exists() {
            fs::create_dir_all(path)?;
            if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                sync_dir(parent)?;
            }
        }
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path.join(LOCK_FILE))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(DirError::Locked(path.to_owned())),
            Err(TryLockError::Error(e)) => return Err(DirError::Io(e)),
        }
        let expected = manifest(context);
        match fs::read_to_string(path.join(MANIFEST_FILE)) {
            Ok(found) if found == expected => {}
            Ok(found) => {
                return Err(if found.lines().next() == Some(FORMAT_LINE) {
                    DirError::WrongChain {
                        expected: expected.lines().skip(1).collect::<Vec<_>>().join(", "),
                        found: found.lines().skip(1).collect::<Vec<_>>().join(", "),
                    }
                } else {
                    DirError::Format(found.lines().next().unwrap_or_default().to_owned())
                });
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                write_manifest(path, &expected)?;
            }
            Err(e) => return Err(DirError::Io(e)),
        }
        Ok(Self {
            path: path.to_owned(),
            _lock: lock,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Opens the safety journal in this directory.
    ///
    /// # Errors
    ///
    /// As [`Journal::open`].
    pub fn journal<R: Encode>(
        &self,
        decode: fn(&[u8]) -> Result<R, DecodeError>,
        compact_at: u64,
    ) -> Result<Journal<R, OsDisk>, JournalError> {
        Journal::open(OsDisk::new(&self.path), decode, compact_at)
    }

    /// Where the block store keeps its database.
    pub fn blocks_path(&self) -> PathBuf {
        self.path.join(BLOCKS_FILE)
    }
}

/// Write, sync, rename, sync the directory: the manifest appears whole or
/// not at all.
fn write_manifest(path: &Path, text: &str) -> io::Result<()> {
    let tmp = path.join(MANIFEST_TMP);
    let mut file = File::create(&tmp)?;
    file.write_all(text.as_bytes())?;
    crashpoint::hit("dir.manifest.after_write");
    file.sync_all()?;
    drop(file);
    crashpoint::hit("dir.manifest.after_sync");
    fs::rename(&tmp, path.join(MANIFEST_FILE))?;
    crashpoint::hit("dir.manifest.after_rename");
    sync_dir(path)
}
