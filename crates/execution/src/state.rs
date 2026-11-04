//! Application state: per-account key-value entries and nonces, in ordered
//! maps so the root does not depend on insertion order.

use std::collections::BTreeMap;

use sagittarius_types::{
    AccountId, BlockId, Digest, Domain, Encode, Hasher, Height, codec::encode_bytes,
};

use crate::body::Op;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KvState {
    entries: BTreeMap<(AccountId, Vec<u8>), Vec<u8>>,
    /// Next expected nonce per account; absent means 0.
    nonces: BTreeMap<AccountId, u64>,
}

impl KvState {
    pub fn nonce(&self, account: &AccountId) -> u64 {
        self.nonces.get(account).copied().unwrap_or(0)
    }

    pub fn get(&self, account: &AccountId, key: &[u8]) -> Option<&[u8]> {
        self.entries
            .get(&(*account, key.to_vec()))
            .map(Vec::as_slice)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Advances `account`'s nonce by one.
    pub fn advance_nonce(&mut self, account: AccountId) {
        *self.nonces.entry(account).or_insert(0) += 1;
    }

    /// Applies operations in order, in `account`'s namespace.
    pub fn apply(&mut self, account: AccountId, ops: Vec<Op>) {
        for op in ops {
            match op {
                Op::Put { key, value } => {
                    self.entries.insert((account, key), value);
                }
                Op::Delete { key } => {
                    self.entries.remove(&(account, key));
                }
            }
        }
    }

    /// The canonical bytes the root commits to: `height ‖ block_id ‖
    /// entries ‖ nonces`, each sequence `u32`-counted and in key order, each
    /// entry `account ‖ key ‖ value` (byte strings length-prefixed), each
    /// nonce `account ‖ u64`.
    pub fn root_preimage(&self, height: Height, block_id: &BlockId) -> Vec<u8> {
        let mut out = Vec::new();
        height.encode(&mut out);
        block_id.encode(&mut out);
        count(self.entries.len()).encode(&mut out);
        for ((account, key), value) in &self.entries {
            account.encode(&mut out);
            encode_bytes(key, &mut out);
            encode_bytes(value, &mut out);
        }
        count(self.nonces.len()).encode(&mut out);
        for (account, nonce) in &self.nonces {
            account.encode(&mut out);
            nonce.encode(&mut out);
        }
        out
    }

    /// The local state root after the block at `height` (D-52; not
    /// certified, D-19).
    pub fn root(&self, hasher: &impl Hasher, height: Height, block_id: &BlockId) -> Digest {
        hasher.digest(Domain::StateRoot, &self.root_preimage(height, block_id))
    }
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}
