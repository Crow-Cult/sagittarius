//! Domain types shared by every Sagittarius module.
//!
//! This crate has no dependencies and performs no I/O. Hashing and signature
//! schemes are supplied by `sagittarius-crypto` through the traits defined here.

pub mod codec;
pub mod primitives;
pub mod quorum;
pub mod validator;

pub use codec::{Decode, DecodeError, DecodeLimits, Encode, Reader, decode_exact};
pub use primitives::{
    Digest, EpochNumber, Height, PublicKeyBytes, Round, SignatureBytes, ValidatorId, VotingPower,
};
pub use quorum::{quorum_threshold, weak_quorum_threshold};
pub use validator::{
    MAX_VALIDATORS, PowerError, Validator, ValidatorEntry, ValidatorIdScheme, ValidatorSet,
    ValidatorSetError,
};
