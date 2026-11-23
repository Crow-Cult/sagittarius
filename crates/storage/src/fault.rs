//! Faulty disks for crash tests (D-81). Enabled by the `faults` feature.
//!
//! [`FaultyDisk`] stands under the journal and [`FaultyBackend`] under
//! `redb`. Both keep what is durable apart from what was only written, and
//! [`FaultyDisk::crash`] / [`FaultyBackend::crash`] build the disk a power
//! cut leaves behind: everything synced, plus a seeded, arbitrary part of
//! what was not, torn or zero-filled. They can also fail syncs and writes,
//! cut the power after a number of operations, and flip bits.

use std::collections::BTreeMap;
use std::fmt;
use std::io;
use std::sync::{Arc, Mutex, MutexGuard};

use redb::StorageBackend;

use crate::disk::Disk;

/// `SplitMix64`: a small seeded generator for fault choices.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `0..n` (`0` when `n == 0`).
    pub fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            return 0;
        }
        usize::try_from(self.next_u64() % n as u64).unwrap_or(0)
    }

    pub fn chance(&mut self, one_in: usize) -> bool {
        self.below(one_in) == 0
    }
}

fn cut_error() -> io::Error {
    io::Error::other("power cut")
}

/// Keeps `durable`, then a random part of an unsynced append: a prefix, and
/// possibly a zero-filled stretch (the size reached the disk, the data did
/// not). A change that is not an append leaves the old or the new contents.
fn survivor(durable: &[u8], current: &[u8], rng: &mut Rng) -> Vec<u8> {
    if current.starts_with(durable) {
        let tail = &current[durable.len()..];
        let keep = rng.below(tail.len() + 1);
        let mut out = durable.to_vec();
        out.extend_from_slice(&tail[..keep]);
        if keep > 0 && rng.chance(3) {
            let from = durable.len() + rng.below(keep);
            out[from..].fill(0);
        }
        out
    } else if rng.chance(2) {
        durable.to_vec()
    } else {
        current.to_vec()
    }
}

#[derive(Clone, Debug, Default)]
struct Inode {
    durable: Vec<u8>,
    current: Vec<u8>,
}

#[derive(Clone, Debug)]
enum DirOp {
    Link(String, usize),
    Unlink(String),
}

#[derive(Debug, Default)]
struct DiskState {
    inodes: Vec<Inode>,
    dir: BTreeMap<String, usize>,
    durable_dir: BTreeMap<String, usize>,
    /// Directory changes since the last directory sync, in order.
    dir_log: Vec<DirOp>,
    fail_syncs: usize,
    fail_writes: usize,
    cut_after: Option<u64>,
    ops: u64,
}

impl DiskState {
    /// Counts a mutating operation; fails once the power is cut.
    fn op(&mut self) -> io::Result<()> {
        self.ops += 1;
        match self.cut_after {
            Some(n) if self.ops > n => Err(cut_error()),
            _ => Ok(()),
        }
    }

    fn inode(&mut self, name: &str) -> io::Result<&mut Inode> {
        let i = *self
            .dir
            .get(name)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, name.to_owned()))?;
        Ok(&mut self.inodes[i])
    }

    fn apply(dir: &mut BTreeMap<String, usize>, op: &DirOp) {
        match op {
            DirOp::Link(name, i) => {
                dir.insert(name.clone(), *i);
            }
            DirOp::Unlink(name) => {
                dir.remove(name);
            }
        }
    }

    fn log(&mut self, op: DirOp) {
        Self::apply(&mut self.dir, &op);
        self.dir_log.push(op);
    }
}

/// An in-memory directory that loses what was not synced when it crashes.
#[derive(Clone, Default)]
pub struct FaultyDisk(Arc<Mutex<DiskState>>);

impl fmt::Debug for FaultyDisk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = self.state();
        f.debug_struct("FaultyDisk")
            .field("files", &s.dir.keys().collect::<Vec<_>>())
            .field("ops", &s.ops)
            .finish_non_exhaustive()
    }
}

impl FaultyDisk {
    pub fn new() -> Self {
        Self::default()
    }

    fn state(&self) -> MutexGuard<'_, DiskState> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The next `n` syncs fail and make nothing durable.
    pub fn fail_syncs(&self, n: usize) {
        self.state().fail_syncs = n;
    }

    /// The next `n` appends store half their bytes, then fail.
    pub fn fail_writes(&self, n: usize) {
        self.state().fail_writes = n;
    }

    /// After `n` more mutating operations, every operation fails.
    pub fn cut_power_after(&self, n: u64) {
        let mut s = self.state();
        s.cut_after = Some(s.ops + n);
    }

    /// Mutating operations so far.
    pub fn ops(&self) -> u64 {
        self.state().ops
    }

    /// Flips bit `bit` of byte `offset` of `name`, synced or not.
    pub fn flip(&self, name: &str, offset: usize, bit: u8) {
        let mut s = self.state();
        if let Ok(inode) = s.inode(name) {
            for data in [&mut inode.durable, &mut inode.current] {
                if let Some(b) = data.get_mut(offset) {
                    *b ^= 1 << (bit % 8);
                }
            }
        }
    }

    /// The disk after a power cut now: a fresh handle, faults cleared.
    #[must_use]
    pub fn crash(&self, rng: &mut Rng) -> Self {
        let s = self.state();
        let mut dir = s.durable_dir.clone();
        let applied = rng.below(s.dir_log.len() + 1);
        for op in &s.dir_log[..applied] {
            DiskState::apply(&mut dir, op);
        }
        let inodes = s
            .inodes
            .iter()
            .map(|i| {
                let data = survivor(&i.durable, &i.current, rng);
                Inode {
                    durable: data.clone(),
                    current: data,
                }
            })
            .collect();
        Self(Arc::new(Mutex::new(DiskState {
            inodes,
            durable_dir: dir.clone(),
            dir,
            ..DiskState::default()
        })))
    }
}

impl Disk for FaultyDisk {
    fn read(&self, name: &str) -> io::Result<Option<Vec<u8>>> {
        let s = self.state();
        Ok(s.dir.get(name).map(|&i| s.inodes[i].current.clone()))
    }

    fn write_new(&mut self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let mut s = self.state();
        s.op()?;
        if let Ok(inode) = s.inode(name) {
            inode.current = bytes.to_vec();
        } else {
            let i = s.inodes.len();
            s.inodes.push(Inode {
                durable: Vec::new(),
                current: bytes.to_vec(),
            });
            s.log(DirOp::Link(name.to_owned(), i));
        }
        Ok(())
    }

    fn append(&mut self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let mut s = self.state();
        s.op()?;
        if s.fail_writes > 0 {
            s.fail_writes -= 1;
            let keep = bytes.len() / 2;
            s.inode(name)?.current.extend_from_slice(&bytes[..keep]);
            return Err(io::Error::other("injected write failure"));
        }
        s.inode(name)?.current.extend_from_slice(bytes);
        Ok(())
    }

    fn truncate(&mut self, name: &str, len: u64) -> io::Result<()> {
        let mut s = self.state();
        s.op()?;
        let len = usize::try_from(len).map_err(io::Error::other)?;
        s.inode(name)?.current.resize(len, 0);
        Ok(())
    }

    fn sync(&mut self, name: &str) -> io::Result<()> {
        let mut s = self.state();
        s.op()?;
        if s.fail_syncs > 0 {
            s.fail_syncs -= 1;
            return Err(io::Error::other("injected sync failure"));
        }
        let inode = s.inode(name)?;
        inode.durable = inode.current.clone();
        Ok(())
    }

    fn rename(&mut self, from: &str, to: &str) -> io::Result<()> {
        let mut s = self.state();
        s.op()?;
        let i = *s
            .dir
            .get(from)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, from.to_owned()))?;
        s.log(DirOp::Link(to.to_owned(), i));
        s.log(DirOp::Unlink(from.to_owned()));
        Ok(())
    }

    fn remove(&mut self, name: &str) -> io::Result<()> {
        let mut s = self.state();
        s.op()?;
        if s.dir.contains_key(name) {
            s.log(DirOp::Unlink(name.to_owned()));
        }
        Ok(())
    }

    fn sync_dir(&mut self) -> io::Result<()> {
        let mut s = self.state();
        s.op()?;
        if s.fail_syncs > 0 {
            s.fail_syncs -= 1;
            return Err(io::Error::other("injected sync failure"));
        }
        s.durable_dir = s.dir.clone();
        s.dir_log.clear();
        Ok(())
    }
}

#[derive(Clone, Debug)]
enum BackendOp {
    Write(u64, Vec<u8>),
    SetLen(u64),
}

#[derive(Debug, Default)]
struct BackendState {
    durable: Vec<u8>,
    current: Vec<u8>,
    /// Writes since the last sync, in order.
    log: Vec<BackendOp>,
    fail_syncs: usize,
    cut_after: Option<u64>,
    ops: u64,
}

impl BackendState {
    fn op(&mut self) -> io::Result<()> {
        self.ops += 1;
        match self.cut_after {
            Some(n) if self.ops > n => Err(cut_error()),
            _ => Ok(()),
        }
    }
}

/// Applies `op`; a write torn after `sectors` 512-byte sectors if given.
fn apply(data: &mut Vec<u8>, op: &BackendOp, sectors: Option<usize>) {
    match op {
        BackendOp::SetLen(len) => data.resize(usize::try_from(*len).unwrap_or(0), 0),
        BackendOp::Write(offset, bytes) => {
            let at = usize::try_from(*offset).unwrap_or(0);
            let n = sectors.map_or(bytes.len(), |s| (s * 512).min(bytes.len()));
            if data.len() < at + n {
                data.resize(at + n, 0);
            }
            data[at..at + n].copy_from_slice(&bytes[..n]);
        }
    }
}

/// A `redb` storage backend that loses or tears unsynced writes on a crash.
#[derive(Clone, Default)]
pub struct FaultyBackend(Arc<Mutex<BackendState>>);

impl fmt::Debug for FaultyBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = self.state();
        f.debug_struct("FaultyBackend")
            .field("len", &s.current.len())
            .field("unsynced", &s.log.len())
            .finish_non_exhaustive()
    }
}

impl FaultyBackend {
    pub fn new() -> Self {
        Self::default()
    }

    fn state(&self) -> MutexGuard<'_, BackendState> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The next `n` syncs fail and make nothing durable.
    pub fn fail_syncs(&self, n: usize) {
        self.state().fail_syncs = n;
    }

    /// After `n` more mutating operations, every operation fails.
    pub fn cut_power_after(&self, n: u64) {
        let mut s = self.state();
        s.cut_after = Some(s.ops + n);
    }

    /// Mutating operations so far.
    pub fn ops(&self) -> u64 {
        self.state().ops
    }

    /// The current image.
    pub fn image(&self) -> Vec<u8> {
        self.state().current.clone()
    }

    /// Flips a bit of the stored image, synced or not.
    pub fn flip(&self, offset: usize, bit: u8) {
        let mut s = self.state();
        let BackendState {
            durable, current, ..
        } = &mut *s;
        for data in [durable, current] {
            if let Some(b) = data.get_mut(offset) {
                *b ^= 1 << (bit % 8);
            }
        }
    }

    /// The image after a power cut now: synced data, then each unsynced
    /// operation in order with probability one half, writes sometimes torn
    /// at a 512-byte sector.
    #[must_use]
    pub fn crash(&self, rng: &mut Rng) -> Self {
        let s = self.state();
        let mut data = s.durable.clone();
        for op in &s.log {
            if rng.chance(2) {
                let torn = match op {
                    BackendOp::Write(_, b) if rng.chance(4) => Some(rng.below(b.len() / 512 + 1)),
                    _ => None,
                };
                apply(&mut data, op, torn);
            }
        }
        Self(Arc::new(Mutex::new(BackendState {
            durable: data.clone(),
            current: data,
            ..BackendState::default()
        })))
    }
}

impl StorageBackend for FaultyBackend {
    fn len(&self) -> Result<u64, io::Error> {
        Ok(self.state().current.len() as u64)
    }

    fn read(&self, offset: u64, out: &mut [u8]) -> Result<(), io::Error> {
        let s = self.state();
        let at = usize::try_from(offset).map_err(io::Error::other)?;
        let src = s
            .current
            .get(at..at + out.len())
            .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "read past end"))?;
        out.copy_from_slice(src);
        Ok(())
    }

    fn set_len(&self, len: u64) -> Result<(), io::Error> {
        let mut s = self.state();
        s.op()?;
        let op = BackendOp::SetLen(len);
        apply(&mut s.current, &op, None);
        s.log.push(op);
        Ok(())
    }

    fn sync_data(&self) -> Result<(), io::Error> {
        let mut s = self.state();
        s.op()?;
        if s.fail_syncs > 0 {
            s.fail_syncs -= 1;
            return Err(io::Error::other("injected sync failure"));
        }
        let BackendState {
            durable, current, ..
        } = &mut *s;
        durable.clone_from(current);
        s.log.clear();
        Ok(())
    }

    fn write(&self, offset: u64, data: &[u8]) -> Result<(), io::Error> {
        let mut s = self.state();
        s.op()?;
        let op = BackendOp::Write(offset, data.to_vec());
        apply(&mut s.current, &op, None);
        s.log.push(op);
        Ok(())
    }
}
