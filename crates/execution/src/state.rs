//! Application state: per-account key-value entries and nonces, in ordered
//! maps, with an incremental multiset hash of their contents (D-99).
//!
//! The root no longer hashes the whole state per block. Every element, an
//! entry `0x00 ‖ account ‖ key ‖ value` or a nonce `0x01 ‖ account ‖ u64`,
//! expands to 1,024 lanes of 16 bits (the `StateElement` XOF, little-endian
//! lanes), and the accumulator is their lane-wise sum modulo 2^16 (`LtHash16`).
//! Writing an element adds its lanes; overwriting or deleting one subtracts
//! the old lanes. The cost per block follows the block's changes, and the
//! accumulator depends only on the set of elements, never on the order in
//! which they changed.

use std::collections::BTreeMap;

use sagittarius_types::{
    AccountId, BlockId, Decode, DecodeError, DecodeLimits, Digest, Domain, Encode, Hasher, Height,
    codec::{Reader, encode_bytes},
};

use crate::body::Op;

/// Lanes in the accumulator.
pub const LANES: usize = 1024;
/// Bytes of XOF output per element, and of the encoded accumulator.
pub const LTHASH_BYTES: usize = LANES * 2;

const ENTRY_TAG: u8 = 0;
const NONCE_TAG: u8 = 1;

/// Snapshot format version (D-100).
pub const SNAPSHOT_VERSION: u8 = 1;

/// `LtHash16`: a multiset hash with 1,024 lanes of 16 bits.
#[derive(Clone, PartialEq, Eq)]
pub struct LtHash16([u16; LANES]);

impl Default for LtHash16 {
    fn default() -> Self {
        Self([0; LANES])
    }
}

impl std::fmt::Debug for LtHash16 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "LtHash16({:04x}{:04x}…)", self.0[0], self.0[1])
    }
}

impl LtHash16 {
    fn lanes(hasher: &impl Hasher, element: &[u8]) -> [u16; LANES] {
        let mut bytes = [0u8; LTHASH_BYTES];
        hasher.expand(Domain::StateElement, element, &mut bytes);
        let mut lanes = [0u16; LANES];
        for (lane, pair) in lanes.iter_mut().zip(bytes.chunks_exact(2)) {
            *lane = u16::from_le_bytes([pair[0], pair[1]]);
        }
        lanes
    }

    pub fn add(&mut self, hasher: &impl Hasher, element: &[u8]) {
        for (acc, lane) in self.0.iter_mut().zip(Self::lanes(hasher, element)) {
            *acc = acc.wrapping_add(lane);
        }
    }

    pub fn remove(&mut self, hasher: &impl Hasher, element: &[u8]) {
        for (acc, lane) in self.0.iter_mut().zip(Self::lanes(hasher, element)) {
            *acc = acc.wrapping_sub(lane);
        }
    }

    /// The lanes as little-endian `u16`s.
    pub fn to_bytes(&self) -> Vec<u8> {
        self.0.iter().flat_map(|l| l.to_le_bytes()).collect()
    }
}

fn entry_element(account: &AccountId, key: &[u8], value: &[u8]) -> Vec<u8> {
    let mut out = vec![ENTRY_TAG];
    account.encode(&mut out);
    encode_bytes(key, &mut out);
    encode_bytes(value, &mut out);
    out
}

fn nonce_element(account: &AccountId, nonce: u64) -> Vec<u8> {
    let mut out = vec![NONCE_TAG];
    account.encode(&mut out);
    nonce.encode(&mut out);
    out
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KvState {
    entries: BTreeMap<(AccountId, Vec<u8>), Vec<u8>>,
    /// Next expected nonce per account; absent means 0.
    nonces: BTreeMap<AccountId, u64>,
    acc: LtHash16,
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

    /// The multiset hash of every entry and nonce.
    pub fn accumulator(&self) -> &LtHash16 {
        &self.acc
    }

    /// Advances `account`'s nonce by one.
    pub fn advance_nonce(&mut self, hasher: &impl Hasher, account: AccountId) {
        let nonce = self.nonces.entry(account).or_insert(0);
        if *nonce > 0 {
            self.acc.remove(hasher, &nonce_element(&account, *nonce));
        }
        *nonce += 1;
        self.acc.add(hasher, &nonce_element(&account, *nonce));
    }

    /// Applies operations in order, in `account`'s namespace.
    pub fn apply(&mut self, hasher: &impl Hasher, account: AccountId, ops: Vec<Op>) {
        for op in ops {
            match op {
                Op::Put { key, value } => {
                    if let Some(old) = self.entries.get(&(account, key.clone())) {
                        self.acc.remove(hasher, &entry_element(&account, &key, old));
                    }
                    self.acc.add(hasher, &entry_element(&account, &key, &value));
                    self.entries.insert((account, key), value);
                }
                Op::Delete { key } => {
                    if let Some(old) = self.entries.remove(&(account, key.clone())) {
                        self.acc
                            .remove(hasher, &entry_element(&account, &key, &old));
                    }
                }
            }
        }
    }

    /// The bytes the root commits to: `height ‖ block_id ‖ accumulator`.
    pub fn root_preimage(&self, height: Height, block_id: &BlockId) -> Vec<u8> {
        let mut out = Vec::with_capacity(8 + 32 + LTHASH_BYTES);
        height.encode(&mut out);
        block_id.encode(&mut out);
        out.extend_from_slice(&self.acc.to_bytes());
        out
    }

    /// The local state root after the block at `height` (D-52, D-99; not
    /// certified, D-19).
    pub fn root(&self, hasher: &impl Hasher, height: Height, block_id: &BlockId) -> Digest {
        hasher.digest(Domain::StateRoot, &self.root_preimage(height, block_id))
    }

    /// The canonical contents (D-100): `version ‖ entries ‖ nonces`, each
    /// sequence `u32`-counted and in key order, each entry `account ‖ key ‖
    /// value` (byte strings length-prefixed), each nonce `account ‖ u64`.
    /// The accumulator is not stored; [`KvState::from_bytes`] recomputes it.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = vec![SNAPSHOT_VERSION];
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

    /// Decodes [`KvState::to_bytes`] and recomputes the accumulator. Only the
    /// canonical encoding is accepted: keys strictly ascending, no zero nonce,
    /// no trailing bytes.
    ///
    /// # Errors
    ///
    /// On an unknown version or any non-canonical or truncated input.
    pub fn from_bytes(hasher: &impl Hasher, bytes: &[u8]) -> Result<Self, DecodeError> {
        let (&version, rest) = bytes
            .split_first()
            .ok_or(DecodeError::Invalid("empty snapshot"))?;
        if version != SNAPSHOT_VERSION {
            return Err(DecodeError::InvalidTag {
                type_name: "snapshot version",
                tag: version,
            });
        }
        let mut reader = Reader::new(rest, DecodeLimits::new(u32::MAX, u32::MAX));
        let mut state = Self::default();
        for _ in 0..reader.seq_len()? {
            let account = AccountId::decode(&mut reader)?;
            let key = reader.bytes()?.to_vec();
            let value = reader.bytes()?.to_vec();
            if state
                .entries
                .last_key_value()
                .is_some_and(|(last, _)| *last >= (account, key.clone()))
            {
                return Err(DecodeError::Invalid("entries out of order"));
            }
            state
                .acc
                .add(hasher, &entry_element(&account, &key, &value));
            state.entries.insert((account, key), value);
        }
        for _ in 0..reader.seq_len()? {
            let account = AccountId::decode(&mut reader)?;
            let nonce = u64::decode(&mut reader)?;
            if nonce == 0 {
                return Err(DecodeError::Invalid("zero nonce"));
            }
            if state
                .nonces
                .last_key_value()
                .is_some_and(|(last, _)| *last >= account)
            {
                return Err(DecodeError::Invalid("nonces out of order"));
            }
            state.acc.add(hasher, &nonce_element(&account, nonce));
            state.nonces.insert(account, nonce);
        }
        reader.finish()?;
        Ok(state)
    }

    /// The accumulator recomputed from the contents; equal to
    /// [`KvState::accumulator`] unless the incremental updates are wrong.
    pub fn recompute(&self, hasher: &impl Hasher) -> LtHash16 {
        let mut acc = LtHash16::default();
        for ((account, key), value) in &self.entries {
            acc.add(hasher, &entry_element(account, key, value));
        }
        for (account, nonce) in &self.nonces {
            acc.add(hasher, &nonce_element(account, *nonce));
        }
        acc
    }
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}
