//! Domain types shared by every Sagittarius module.
//!
//! This crate has no dependencies and performs no I/O. Hashing and signature
//! schemes are supplied by `sagittarius-crypto` through the traits defined here.

// D-185: no float arithmetic in core crates (tests may use it).
#![cfg_attr(not(test), deny(clippy::float_arithmetic))]

pub mod bitmap;
pub mod block;
pub mod cert;
pub mod codec;
pub mod context;
pub mod domain;
pub mod entry;
pub mod epoch;
pub mod evidence;
pub mod interfaces;
pub mod message;
pub mod params;
pub mod payload;
pub mod primitives;
pub mod quorum;
pub mod scheme;
pub mod state_cert;
pub mod statement;
pub mod transaction;
pub mod validator;

#[cfg(test)]
mod test_scheme;

pub use bitmap::{BitmapError, SignerBitmap};
pub use block::{
    AnchorError, Block, BlockError, BlockHeader, BlockValidator, MAX_CLOCK_AHEAD, ParentRef,
    ValidatedBlock, genesis_header, genesis_id,
};
pub use cert::{
    CertError, CertVerifier, CertificateProof, ParentCertificate, QuorumCertificate, Timeout,
    TimeoutCertificate, VerifiedParent, VerifiedQc, VerifiedTc, VerifiedTimeout, VerifiedVote,
    Vote,
};
pub use codec::{Decode, DecodeError, DecodeLimits, Encode, Reader, decode_exact, encode_bytes};
pub use context::{
    PROTOCOL_V2, PROTOCOL_V3, PROTOCOL_V4, PROTOCOL_V5, PROTOCOL_VERSION, ProtocolContext,
};
pub use domain::Domain;
pub use entry::{EntryRules, Identified, Lane};
pub use epoch::{EpochRecord, SetChange, SetChangeStatement, entries_hash};
pub use evidence::{
    ClaimBody, ClaimOrBlock, ENTRY_EVIDENCE, ENTRY_REGISTRATION, Evidence, EvidenceError, Offence,
    Registration, Slot,
};
pub use interfaces::{
    BlockStore, CommitProof, ExecutionResult, Executor, ExecutorSnapshot, SafetyJournal,
};
pub use message::{
    ConsensusMsg, NewView, NewViewError, Proposal, ProposalError, SignedProposal, SyncKind,
    SyncRequest, SyncResponse, TimeoutMsg, ValidatedProposal, VerifiedNewView,
};
pub use params::{
    DecodeWith, LimitsError, ProtocolLimits, Timing, TimingError, Wire, decode_exact_with,
};
pub use payload::{InlinePayload, Payload, PayloadError};
pub use primitives::{
    AccountId, BlockId, ChainId, CommitId, Digest, EffectId, EpochNumber, FetchId, Height,
    IntentId, JournalSequence, Millis, PayloadHash, PublicKeyBytes, RequestId, Round,
    SignatureBytes, TimerId, TxId, ValidatorId, VotingPower,
};
pub use quorum::{quorum_threshold, weak_quorum_threshold};
pub use scheme::{Hasher, SignatureCheck, SignatureError, Signer, Verifier, WalletVerifier};
pub use state_cert::{
    CERTIFY_EVERY, COMMITMENT_LTHASH, COMMITMENT_TREE, EpochLink, MAX_EPOCH_LINKS,
    MAX_SNAPSHOT_BYTES, SnapshotOffer, SnapshotRequest, SnapshotResponse, StateCertificate,
    StateClaim, StateStatement, StateVote, VerifiedStateCert, VerifiedStateVote, commitments,
    is_certified_height,
};
pub use statement::{ProposalStatement, Statement, TimeoutStatement, VoteStatement};
pub use transaction::{
    ENTRY_AGENT_TRANSACTION, ENTRY_SET_CHANGE, ENTRY_TRANSACTION, ENTRY_WALLET_ACTION, Transaction,
    TransactionError, VerifiedTransaction, account_id,
};
pub use validator::{
    HashedIds, MAX_VALIDATORS, PowerError, Validator, ValidatorEntry, ValidatorIdScheme,
    ValidatorSet, ValidatorSetError,
};
