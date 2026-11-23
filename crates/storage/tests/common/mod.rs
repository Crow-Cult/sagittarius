//! Shared helpers for the storage tests.

#![allow(dead_code, unreachable_pub)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use sagittarius_types::{DecodeError, Encode};

/// A fresh directory under the system temp directory, removed on drop.
#[derive(Debug)]
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(tag: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("sagittarius-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        Self(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An opaque journal record: its bytes, encoded as they are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rec(pub Vec<u8>);

impl Encode for Rec {
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.0);
    }
}

#[allow(clippy::unnecessary_wraps)] // the journal's decode signature
pub fn rec(bytes: &[u8]) -> Result<Rec, DecodeError> {
    Ok(Rec(bytes.to_vec()))
}
