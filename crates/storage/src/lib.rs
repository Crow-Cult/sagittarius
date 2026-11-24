//! Durable storage for a validator (M4, E4.2): the data directory, the
//! safety journal, and the block store.
//!
//! - [`DataDir`] (D-78): one directory per node, held by an exclusive OS
//!   lock, with a manifest naming its chain.
//! - [`Journal`] (D-79): the safety journal, an append-only file of
//!   checksummed frames, synced before each acknowledgment; any write
//!   failure stops it for good.
//! - [`BlockDb`] (D-78, D-80): the block store on `redb`, finalizing each
//!   batch in one durable transaction and reading blocks back only through
//!   anchored validation.
//!
//! With the `faults` feature, [`fault`] adds disks that lose, tear, and
//! corrupt writes, and crash points abort the process for kill tests (D-81).

mod crashpoint;
mod crc;
pub mod dir;
pub mod disk;
pub mod journal;
pub mod store;

#[cfg(feature = "faults")]
pub mod fault;

#[cfg(feature = "faults")]
pub use crashpoint::hits as crash_point_hits;
pub use dir::{DataDir, DirError};
pub use disk::{Disk, OsDisk};
pub use journal::{Journal, JournalError};
pub use store::{BlockDb, DbError, EpochLinkRecord, STATE_CERTS_KEPT, StoredLink};
