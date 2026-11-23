//! The file operations the journal needs, behind a trait so tests can put a
//! disk that loses unsynced writes, tears them, or fails under it (D-81).

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

/// Files in one directory, by name.
///
/// Nothing is durable until synced: file contents by [`Disk::sync`], and
/// creations, renames, and removals by [`Disk::sync_dir`].
pub trait Disk {
    /// The whole file, or `None` if it does not exist.
    fn read(&self, name: &str) -> io::Result<Option<Vec<u8>>>;

    /// Creates the file, or empties it, and writes `bytes`.
    fn write_new(&mut self, name: &str, bytes: &[u8]) -> io::Result<()>;

    /// Appends to an existing file.
    fn append(&mut self, name: &str, bytes: &[u8]) -> io::Result<()>;

    fn truncate(&mut self, name: &str, len: u64) -> io::Result<()>;

    /// Makes the file's contents durable (`fdatasync`).
    fn sync(&mut self, name: &str) -> io::Result<()>;

    /// Atomically replaces `to` with `from`.
    fn rename(&mut self, from: &str, to: &str) -> io::Result<()>;

    /// Removes the file if it exists.
    fn remove(&mut self, name: &str) -> io::Result<()>;

    /// Makes creations, renames, and removals durable.
    fn sync_dir(&mut self) -> io::Result<()>;
}

/// The operating system's file system, rooted at one directory.
#[derive(Debug)]
pub struct OsDisk {
    root: PathBuf,
    open: HashMap<String, File>,
}

impl OsDisk {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            open: HashMap::new(),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn file(&mut self, name: &str) -> io::Result<&mut File> {
        if !self.open.contains_key(name) {
            let file = OpenOptions::new()
                .read(true)
                .append(true)
                .open(self.root.join(name))?;
            self.open.insert(name.to_owned(), file);
        }
        self.open
            .get_mut(name)
            .ok_or_else(|| io::Error::other("file handle"))
    }
}

impl Disk for OsDisk {
    fn read(&self, name: &str) -> io::Result<Option<Vec<u8>>> {
        match File::open(self.root.join(name)) {
            Ok(mut f) => {
                let mut out = Vec::new();
                f.read_to_end(&mut out)?;
                Ok(Some(out))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn write_new(&mut self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.open.remove(name);
        let mut file = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(self.root.join(name))?;
        file.write_all(bytes)?;
        drop(file);
        Ok(())
    }

    fn append(&mut self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.file(name)?.write_all(bytes)
    }

    fn truncate(&mut self, name: &str, len: u64) -> io::Result<()> {
        self.file(name)?.set_len(len)
    }

    fn sync(&mut self, name: &str) -> io::Result<()> {
        self.file(name)?.sync_data()
    }

    fn rename(&mut self, from: &str, to: &str) -> io::Result<()> {
        self.open.remove(from);
        self.open.remove(to);
        fs::rename(self.root.join(from), self.root.join(to))
    }

    fn remove(&mut self, name: &str) -> io::Result<()> {
        self.open.remove(name);
        match fs::remove_file(self.root.join(name)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    }

    fn sync_dir(&mut self) -> io::Result<()> {
        sync_dir(&self.root)
    }
}

/// `fsync` on a directory, so entries created or renamed in it are durable.
pub(crate) fn sync_dir(path: &Path) -> io::Result<()> {
    File::open(path)?.sync_all()
}
