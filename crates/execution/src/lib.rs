//! Toy executor for Sagittarius (E3.4, EXEC-01).
//!
//! Applies finalized blocks to a key-value state (D-52) under the D-17
//! transaction envelope: each payload entry gets a [`Receipt`], each block a
//! local state root, and the commit cursor makes replay idempotent. The root
//! is not certified by consensus (D-19); equal roots at equal heights are a
//! simulator check, not a protocol rule.
//!
//! It also holds what the order book builds its commitments from: the
//! `LtHash16` accumulator (commitment version 1, D-99) and the persistent
//! sparse Merkle tree of commitment version 2 with its proofs ([`tree`],
//! D-202, D-204).
//!
//! Deterministic and free of I/O. Depends only on `sagittarius-types`;
//! hashing and signature checks come through its `Hasher` and `Verifier`
//! traits.

// D-185: no float arithmetic in core crates (tests may use it).
#![cfg_attr(not(test), deny(clippy::float_arithmetic))]

pub mod body;
mod executor;
pub mod receipt;
mod state;
pub mod system;
pub mod tree;

pub use body::{Body, BodyLimits, Op};
pub use executor::{ExecutionError, KvExecutor};
pub use receipt::Receipt;
pub use state::{
    KvState, LANES, LTHASH_BYTES, LtHash16, SNAPSHOT_VERSION, SNAPSHOT_VERSION_SYSTEM,
};
pub use system::{SetChangeOutcome, SystemState, set_change_body};
pub use tree::{ProofError, StateProof, StateTree};
