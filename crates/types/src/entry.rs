//! Payload entries other than transactions in the mempool (D-214): how the
//! node tells a core-crate mempool what an entry is without the mempool
//! decoding the application's formats.
//!
//! A transaction's lane is its sender's account (D-86). A wallet action's
//! lane is its wallet account's, and an agent transaction's the pair
//! (account, agent), each sequenced by its own nonce (D-212).

use crate::primitives::{AccountId, PublicKeyBytes, TxId};

/// The nonce sequence an entry belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Lane {
    /// An account's nonce: transactions and wallet actions.
    Account(AccountId),
    /// An agent's own nonce for an account (D-212).
    Agent(AccountId, PublicKeyBytes),
}

/// What an entry's bytes alone say about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identified {
    /// Its ID, as `/tx/{id}` names it.
    pub id: TxId,
    pub lane: Lane,
    pub nonce: u64,
}

/// The application's rules for entries the mempool cannot decode: wallet
/// actions and agent transactions (D-212, D-214). The node implements them
/// over its executor, so admission sees the committed state.
pub trait EntryRules {
    /// The ID, lane and nonce of a kind-tagged entry (`kind ‖ body`), from
    /// its bytes alone; `None` if it does not decode, or is not one the
    /// application takes from clients.
    fn identify(&self, entry: &[u8]) -> Option<Identified>;

    /// The lane's committed next nonce, or why the entry cannot be admitted
    /// now (an agent unknown, under another approval, or expired). Cheap: no
    /// signature is checked.
    ///
    /// # Errors
    ///
    /// A short reason, reported to the client.
    fn next_nonce(&self, entry: &[u8], identified: &Identified) -> Result<u64, &'static str>;

    /// Whether the entry's signature verifies.
    fn verify(&self, entry: &[u8]) -> bool;
}
