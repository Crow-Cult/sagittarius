//! A verifier with memory (D-106).
//!
//! Every node checks a client transaction's signature when its mempool
//! admits it and again when a finalized block executes it. The second check
//! repeats the first exactly: same key, same digest, same signature, same
//! answer. [`CachedVerifier`] remembers signatures that verified and the
//! public keys it has parsed, so the second check is a lookup. It accepts and
//! refuses exactly what [`crate::Ed25519Verifier`] does; only failures are
//! not remembered, so invalid signatures cannot fill the cache.
//!
//! Both caches are bounded and forget their oldest entries first. Clones
//! share one cache, which a mutex guards only for lookups and insertions;
//! the curve arithmetic runs outside it, so worker threads verify in
//! parallel.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};

use ed25519_dalek::{Signature, VerifyingKey};
use sagittarius_types::{Domain, PublicKeyBytes, SignatureBytes, SignatureError, Verifier};

use crate::ed25519::{KeyError, parse_key};
use crate::hash::digest;

/// Verified signatures remembered: about half a minute at 8,000 tx/s.
pub const VERIFIED_CAPACITY: usize = 1 << 18;
/// Parsed public keys remembered.
pub const KEY_CAPACITY: usize = 1 << 16;

/// Counters for operators and tests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CacheStats {
    /// Checks answered from memory.
    pub hits: u64,
    /// Checks that ran the curve arithmetic.
    pub misses: u64,
}

#[derive(Debug)]
struct Fifo<K, V> {
    map: HashMap<K, V>,
    order: VecDeque<K>,
    capacity: usize,
}

impl<K: std::hash::Hash + Eq + Copy, V> Fifo<K, V> {
    fn new(capacity: usize) -> Self {
        Self {
            map: HashMap::new(),
            order: VecDeque::new(),
            capacity: capacity.max(1),
        }
    }

    fn get(&self, key: &K) -> Option<&V> {
        self.map.get(key)
    }

    fn insert(&mut self, key: K, value: V) {
        if self.map.insert(key, value).is_none() {
            self.order.push_back(key);
            while self.order.len() > self.capacity {
                if let Some(old) = self.order.pop_front() {
                    self.map.remove(&old);
                }
            }
        }
    }

    fn len(&self) -> usize {
        self.map.len()
    }
}

#[derive(Debug)]
struct Caches {
    /// BLAKE3 of `key ‖ digest ‖ signature` for every check that passed.
    verified: Fifo<[u8; 32], ()>,
    keys: Fifo<[u8; 32], VerifyingKey>,
    stats: CacheStats,
}

/// [`crate::Ed25519Verifier`] with a shared, bounded memory (D-106).
#[derive(Clone, Debug)]
pub struct CachedVerifier {
    caches: Arc<Mutex<Caches>>,
}

impl Default for CachedVerifier {
    fn default() -> Self {
        Self::with_capacity(VERIFIED_CAPACITY, KEY_CAPACITY)
    }
}

impl CachedVerifier {
    pub fn with_capacity(verified: usize, keys: usize) -> Self {
        Self {
            caches: Arc::new(Mutex::new(Caches {
                verified: Fifo::new(verified),
                keys: Fifo::new(keys),
                stats: CacheStats::default(),
            })),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Caches> {
        self.caches.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn stats(&self) -> CacheStats {
        self.lock().stats
    }

    /// Signatures and keys currently remembered.
    pub fn len(&self) -> (usize, usize) {
        let caches = self.lock();
        (caches.verified.len(), caches.keys.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == (0, 0)
    }
}

impl Verifier for CachedVerifier {
    fn verify(
        &self,
        key: &PublicKeyBytes,
        domain: Domain,
        statement: &[u8],
        signature: &SignatureBytes,
    ) -> Result<(), SignatureError> {
        let message = digest(domain, statement);
        let mut hasher = blake3::Hasher::new();
        hasher.update(key.as_bytes());
        hasher.update(message.as_bytes());
        hasher.update(signature.as_bytes());
        let entry = *hasher.finalize().as_bytes();
        let parsed = {
            let mut caches = self.lock();
            if caches.verified.get(&entry).is_some() {
                caches.stats.hits += 1;
                return Ok(());
            }
            caches.stats.misses += 1;
            caches.keys.get(key.as_bytes()).copied()
        };
        let vk = if let Some(vk) = parsed {
            vk
        } else {
            let vk = parse_key(key).map_err(|_: KeyError| SignatureError::InvalidKey)?;
            self.lock().keys.insert(*key.as_bytes(), vk);
            vk
        };
        vk.verify_strict(
            message.as_bytes(),
            &Signature::from_bytes(signature.as_bytes()),
        )
        .map_err(|_| SignatureError::BadSignature)?;
        self.lock().verified.insert(entry, ());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Ed25519Signer, Ed25519Verifier};

    #[test]
    fn same_answers_as_the_plain_verifier_and_only_successes_are_remembered() {
        let cached = CachedVerifier::with_capacity(4, 2);
        let plain = Ed25519Verifier;
        let signer = Ed25519Signer::from_seed([3; 32]);
        let other = Ed25519Signer::from_seed([4; 32]);
        let key = signer.public_key();
        let good = signer.sign(Domain::Transaction, b"x");
        let forged = other.sign(Domain::Transaction, b"x");
        let cases = [
            (key, Domain::Transaction, &b"x"[..], good),
            (key, Domain::Transaction, &b"y"[..], good),
            (key, Domain::VoteSignature, &b"x"[..], good),
            (key, Domain::Transaction, &b"x"[..], forged),
            (
                PublicKeyBytes::new([0; 32]),
                Domain::Transaction,
                &b"x"[..],
                good,
            ),
            (
                PublicKeyBytes::new([0xff; 32]),
                Domain::Transaction,
                &b"x"[..],
                good,
            ),
        ];
        for _ in 0..2 {
            for (k, d, m, s) in &cases {
                assert_eq!(cached.verify(k, *d, m, s), plain.verify(k, *d, m, s));
            }
        }
        // One valid case, checked twice: one miss, one hit; failures always miss.
        assert_eq!(cached.stats().hits, 1);
        assert_eq!(cached.len().0, 1);
        // A clone shares the memory.
        let clone = cached.clone();
        assert!(clone.verify(&key, Domain::Transaction, b"x", &good).is_ok());
        assert_eq!(cached.stats().hits, 2);
    }

    #[test]
    fn the_oldest_entries_are_forgotten_first() {
        let cached = CachedVerifier::with_capacity(2, 8);
        let signer = Ed25519Signer::from_seed([5; 32]);
        let key = signer.public_key();
        let sigs: Vec<_> = (0u8..3)
            .map(|i| signer.sign(Domain::Transaction, &[i]))
            .collect();
        for (i, s) in sigs.iter().enumerate() {
            cached
                .verify(&key, Domain::Transaction, &[u8::try_from(i).unwrap()], s)
                .unwrap();
        }
        assert_eq!(cached.len().0, 2);
        cached
            .verify(&key, Domain::Transaction, &[2], &sigs[2])
            .unwrap();
        assert_eq!(cached.stats().hits, 1, "the newest is still there");
        cached
            .verify(&key, Domain::Transaction, &[0], &sigs[0])
            .unwrap();
        assert_eq!(cached.stats().hits, 1, "the oldest was forgotten");
    }
}
