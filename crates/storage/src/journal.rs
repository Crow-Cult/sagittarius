//! The safety journal (D-79): an append-only file of checksummed frames.
//!
//! ```text
//! frame = len u32 ‖ seq u64 ‖ crc32c(len ‖ seq) u32 ‖ record [len] ‖ crc32c(all before) u32
//! ```
//!
//! Big-endian, like the canonical codec. Every append is synced before it is
//! acknowledged. On open, a short or bad *last* frame is a write the crash
//! interrupted, which was never acknowledged, and is cut off; a bad frame
//! followed by a good one is corruption of acknowledged history, and the
//! journal refuses to open. The header checksum tells the two apart: a frame
//! whose header verifies has a trustworthy length, so its extent is known.
//!
//! Any write or sync error is final: the journal refuses every later append
//! (signing stops, D-37) and is opened again only after a restart. Above the
//! compaction threshold, the last record is written to a new file, synced,
//! and renamed over the journal; it keeps its sequence number.

use std::fmt;
use std::io;

use sagittarius_types::{DecodeError, Encode, JournalSequence, SafetyJournal};

use crate::crashpoint;
use crate::crc::crc32c;
use crate::disk::{Disk, OsDisk};

pub const JOURNAL_FILE: &str = "safety.journal";
const COMPACT_FILE: &str = "safety.journal.new";
const HEADER: usize = 4 + 8 + 4;
const TRAILER: usize = 4;
/// Largest record accepted (a safety record is at most about 17 KiB).
pub const MAX_RECORD: usize = 1 << 20;
/// Default compaction threshold (D-79).
pub const COMPACT_AT: u64 = 64 << 20;

#[derive(Debug)]
pub enum JournalError {
    Io(io::Error),
    /// A bad frame followed by a good one, or a frame that breaks the format.
    Corrupt {
        offset: u64,
        reason: &'static str,
    },
    /// A frame whose record does not decode.
    Record {
        sequence: JournalSequence,
        error: DecodeError,
    },
    TooLarge(usize),
    /// An earlier write or sync failed; nothing more is appended until the
    /// journal is opened again.
    Failed,
}

impl fmt::Display for JournalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "journal i/o: {e}"),
            Self::Corrupt { offset, reason } => {
                write!(f, "journal corrupt at byte {offset}: {reason}")
            }
            Self::Record { sequence, error } => {
                write!(f, "journal record {sequence} does not decode: {error}")
            }
            Self::TooLarge(n) => write!(f, "record of {n} bytes exceeds {MAX_RECORD}"),
            Self::Failed => write!(f, "journal failed earlier; restart required"),
        }
    }
}

impl std::error::Error for JournalError {}

impl From<io::Error> for JournalError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

/// `len ‖ seq ‖ header_crc ‖ record ‖ crc`.
pub fn encode_frame(sequence: JournalSequence, record: &[u8]) -> Vec<u8> {
    let len = u32::try_from(record.len()).unwrap_or(u32::MAX);
    let mut out = Vec::with_capacity(HEADER + record.len() + TRAILER);
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&sequence.get().to_be_bytes());
    out.extend_from_slice(&crc32c(&out).to_be_bytes());
    out.extend_from_slice(record);
    out.extend_from_slice(&crc32c(&out).to_be_bytes());
    out
}

/// The well-formed frames of a journal file and where its valid prefix ends.
#[derive(Debug, PartialEq, Eq)]
struct Scan {
    frames: Vec<(JournalSequence, std::ops::Range<usize>)>,
    valid_len: usize,
}

fn be_u32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

/// A complete frame at `at` whose header and record checksums verify.
fn frame_at(bytes: &[u8], at: usize) -> Option<(u64, usize)> {
    let rest = bytes.get(at..)?;
    if rest.len() < HEADER + TRAILER {
        return None;
    }
    let len = usize::try_from(be_u32(rest)).ok()?;
    if crc32c(&rest[..12]) != be_u32(&rest[12..]) || len > MAX_RECORD {
        return None;
    }
    let end = HEADER + len + TRAILER;
    if rest.len() < end || crc32c(&rest[..end - TRAILER]) != be_u32(&rest[end - TRAILER..]) {
        return None;
    }
    let seq = u64::from_be_bytes(rest[4..12].try_into().ok()?);
    Some((seq, end))
}

/// Whether any complete, valid frame starts after `at`: then the bad frame at
/// `at` is not the last one.
fn good_frame_after(bytes: &[u8], at: usize) -> bool {
    (at + 1..bytes.len()).any(|o| frame_at(bytes, o).is_some())
}

fn scan(bytes: &[u8]) -> Result<Scan, JournalError> {
    let corrupt = |offset: usize, reason| JournalError::Corrupt {
        offset: offset as u64,
        reason,
    };
    let mut frames = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let rest = &bytes[at..];
        if rest.len() < HEADER {
            break;
        }
        let header_ok = crc32c(&rest[..12]) == be_u32(&rest[12..]);
        if !header_ok {
            if good_frame_after(bytes, at) {
                return Err(corrupt(at, "header checksum"));
            }
            break;
        }
        let len = be_u32(rest) as usize;
        if len > MAX_RECORD {
            return Err(corrupt(at, "record length"));
        }
        let end = HEADER + len + TRAILER;
        if rest.len() < end {
            break;
        }
        if crc32c(&rest[..end - TRAILER]) != be_u32(&rest[end - TRAILER..]) {
            if rest.len() > end {
                return Err(corrupt(at, "record checksum"));
            }
            break;
        }
        let seq = u64::from_be_bytes(rest[4..12].try_into().unwrap_or([0; 8]));
        let expected = frames
            .last()
            .map(|(s, _): &(JournalSequence, _)| s.get() + 1);
        if seq == 0 || expected.is_some_and(|e| e != seq) {
            return Err(corrupt(at, "sequence"));
        }
        frames.push((JournalSequence::new(seq), at + HEADER..at + HEADER + len));
        at += end;
    }
    Ok(Scan {
        frames,
        valid_len: at,
    })
}

/// The safety journal over a [`Disk`].
pub struct Journal<R, D: Disk = OsDisk> {
    disk: D,
    decode: fn(&[u8]) -> Result<R, DecodeError>,
    len: u64,
    frames: usize,
    last: Option<JournalSequence>,
    compact_at: u64,
    failed: bool,
}

impl<R, D: Disk + fmt::Debug> fmt::Debug for Journal<R, D> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Journal")
            .field("disk", &self.disk)
            .field("len", &self.len)
            .field("last", &self.last)
            .field("failed", &self.failed)
            .finish_non_exhaustive()
    }
}

impl<R: Encode, D: Disk> Journal<R, D> {
    /// Opens the journal, creating it if absent, and cuts off a torn last
    /// frame. Refuses corrupt history and records that do not decode.
    pub fn open(
        mut disk: D,
        decode: fn(&[u8]) -> Result<R, DecodeError>,
        compact_at: u64,
    ) -> Result<Self, JournalError> {
        // A compaction that crashed before its rename left the old journal
        // intact; its unfinished copy is discarded.
        disk.remove(COMPACT_FILE)?;
        disk.sync_dir()?;
        let (len, frames, last) = if let Some(bytes) = disk.read(JOURNAL_FILE)? {
            let scan = scan(&bytes)?;
            for (sequence, range) in &scan.frames {
                decode(&bytes[range.clone()]).map_err(|error| JournalError::Record {
                    sequence: *sequence,
                    error,
                })?;
            }
            if scan.valid_len < bytes.len() {
                disk.truncate(JOURNAL_FILE, scan.valid_len as u64)?;
                disk.sync(JOURNAL_FILE)?;
                crashpoint::hit("journal.open.after_cut");
            }
            (
                scan.valid_len as u64,
                scan.frames.len(),
                scan.frames.last().map(|(s, _)| *s),
            )
        } else {
            disk.write_new(JOURNAL_FILE, &[])?;
            disk.sync(JOURNAL_FILE)?;
            disk.sync_dir()?;
            crashpoint::hit("journal.open.after_create");
            (0, 0, None)
        };
        Ok(Self {
            disk,
            decode,
            len,
            frames,
            last,
            compact_at,
            failed: false,
        })
    }

    /// Bytes in the journal file.
    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.frames == 0
    }

    /// The sequence of the last acknowledged record.
    pub fn last(&self) -> Option<JournalSequence> {
        self.last
    }

    /// Whether a write or sync failed (D-79).
    pub fn is_failed(&self) -> bool {
        self.failed
    }

    pub fn disk(&self) -> &D {
        &self.disk
    }

    fn fail(&mut self, e: io::Error) -> JournalError {
        self.failed = true;
        JournalError::Io(e)
    }

    fn compact(&mut self, sequence: JournalSequence, record: &[u8]) -> io::Result<()> {
        let frame = encode_frame(sequence, record);
        self.disk.write_new(COMPACT_FILE, &frame)?;
        crashpoint::hit("journal.compact.after_write");
        self.disk.sync(COMPACT_FILE)?;
        crashpoint::hit("journal.compact.after_sync");
        self.disk.rename(COMPACT_FILE, JOURNAL_FILE)?;
        crashpoint::hit("journal.compact.after_rename");
        self.disk.sync_dir()?;
        crashpoint::hit("journal.compact.after_sync_dir");
        self.len = frame.len() as u64;
        self.frames = 1;
        Ok(())
    }
}

impl<R: Encode, D: Disk> SafetyJournal for Journal<R, D> {
    type Record = R;
    type Error = JournalError;

    fn append(&mut self, record: R) -> Result<JournalSequence, JournalError> {
        if self.failed {
            return Err(JournalError::Failed);
        }
        let bytes = record.to_canonical_bytes();
        if bytes.len() > MAX_RECORD {
            return Err(JournalError::TooLarge(bytes.len()));
        }
        let sequence = match self.last {
            None => JournalSequence::new(1),
            Some(s) => s.checked_next().ok_or(JournalError::Failed)?,
        };
        let frame = encode_frame(sequence, &bytes);
        crashpoint::hit("journal.append.before_write");
        if let Err(e) = self.disk.append(JOURNAL_FILE, &frame) {
            return Err(self.fail(e));
        }
        crashpoint::hit("journal.append.after_write");
        if let Err(e) = self.disk.sync(JOURNAL_FILE) {
            return Err(self.fail(e));
        }
        crashpoint::hit("journal.append.after_sync");
        self.len += frame.len() as u64;
        self.frames += 1;
        self.last = Some(sequence);
        if self.len >= self.compact_at && self.frames > 1 && self.compact(sequence, &bytes).is_err()
        {
            // The record is durable in the old file; only later appends fail.
            self.failed = true;
        }
        Ok(sequence)
    }

    fn recover(&self) -> Result<Vec<(JournalSequence, R)>, JournalError> {
        let bytes = self.disk.read(JOURNAL_FILE)?.unwrap_or_default();
        let scan = scan(&bytes)?;
        scan.frames
            .into_iter()
            .map(|(sequence, range)| {
                (self.decode)(&bytes[range])
                    .map(|r| (sequence, r))
                    .map_err(|error| JournalError::Record { sequence, error })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crc::Crc32c;

    fn frames(seqs: &[(u64, &[u8])]) -> Vec<u8> {
        seqs.iter()
            .flat_map(|(s, r)| encode_frame(JournalSequence::new(*s), r))
            .collect()
    }

    #[test]
    fn frame_layout() {
        let f = encode_frame(JournalSequence::new(7), b"abc");
        assert_eq!(f.len(), HEADER + 3 + TRAILER);
        assert_eq!(&f[..4], &3u32.to_be_bytes());
        assert_eq!(&f[4..12], &7u64.to_be_bytes());
        assert_eq!(be_u32(&f[12..]), crc32c(&f[..12]));
        assert_eq!(&f[16..19], b"abc");
        assert_eq!(be_u32(&f[19..]), Crc32c::new().update(&f[..19]).finish());
    }

    #[test]
    fn torn_tails_are_cut_and_corrupt_history_is_refused() {
        let good = frames(&[(1, b"one"), (2, b"two"), (3, b"three")]);
        let whole = scan(&good).unwrap();
        assert_eq!(whole.frames.len(), 3);
        assert_eq!(whole.valid_len, good.len());
        let last = good.len() - (HEADER + 5 + TRAILER);
        // Every prefix of the last frame, and a zero-filled one, is a torn tail.
        for cut in last..good.len() {
            let s = scan(&good[..cut]).unwrap();
            assert_eq!((s.frames.len(), s.valid_len), (2, last), "cut at {cut}");
            let mut zeroed = good.clone();
            zeroed[cut..].fill(0);
            assert_eq!(scan(&zeroed).unwrap().valid_len, last);
        }
        // A flipped bit in any earlier frame is refused, wherever it lands.
        for at in 0..last {
            let mut bad = good.clone();
            bad[at] ^= 0x10;
            assert!(
                matches!(scan(&bad), Err(JournalError::Corrupt { .. })),
                "flip at {at}"
            );
        }
        // In the last frame it reads as a torn write: never as other data.
        for at in last..good.len() {
            let mut bad = good.clone();
            bad[at] ^= 0x10;
            assert_eq!(scan(&bad).unwrap().frames.len(), 2);
        }
        // Sequences must start above zero and step by one.
        assert!(scan(&frames(&[(0, b"x")])).is_err());
        assert!(scan(&frames(&[(4, b"x"), (6, b"y")])).is_err());
        assert_eq!(
            scan(&frames(&[(4, b"x"), (5, b"y")])).unwrap().frames.len(),
            2
        );
    }
}
