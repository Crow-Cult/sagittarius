//! Seeded clients (D-53): each signs D-17 transactions with its own key and
//! submits them to a random node's queue. Most are valid; a configured share
//! reuse a nonce (stale), skip ahead (gapped), or fail signature checks
//! (invalid), so execution's receipts and duplicate handling get exercised.

use std::str::FromStr;

use sagittarius_crypto::Ed25519Signer;
use sagittarius_types::{Encode, ProtocolContext, Transaction};

use super::consensus::Local;
use crate::cluster::Source;
use crate::fixture::{Fixture, FixtureError};
use crate::node::NodeIndex;
use crate::rng::Rng;

/// The signing key of client `i`; disjoint from the validator keys.
pub fn client_signer(i: usize) -> Ed25519Signer {
    Ed25519Signer::from_seed(blake3::derive_key(
        "sagittarius sim client key v0",
        &(i as u64).to_be_bytes(),
    ))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientConfig {
    pub clients: usize,
    /// Time between submissions (across all clients), ms, inclusive.
    pub every: (u64, u64),
    /// Shares per mille; the rest are valid.
    pub stale: u32,
    pub gapped: u32,
    pub invalid: u32,
    /// No submissions at or after this virtual time.
    pub until: Option<u64>,
}

impl ClientConfig {
    /// `clients` clients submitting every 5 to 20 ms, all valid.
    pub fn valid(clients: usize) -> Self {
        Self {
            clients,
            every: (5, 20),
            stale: 0,
            gapped: 0,
            invalid: 0,
            until: None,
        }
    }

    /// Reads `clients`, `submit_ms = lo..hi`, and optional `stale`, `gapped`,
    /// `invalid` (per mille) and `submit_until_ms`. `None` without `clients`.
    pub fn from_fixture(fixture: &Fixture) -> Result<Option<Self>, FixtureError> {
        if fixture.get("clients").is_none() {
            return Ok(None);
        }
        let optional = |key: &str| -> Result<u32, FixtureError> {
            fixture.get(key).map_or(Ok(0), |_| fixture.parse(key))
        };
        let raw = fixture.require("submit_ms")?;
        let every = raw
            .split_once("..")
            .and_then(|(lo, hi)| Some((u64::from_str(lo).ok()?, u64::from_str(hi).ok()?)))
            .filter(|(lo, hi)| lo <= hi)
            .ok_or_else(|| FixtureError::Invalid {
                key: "submit_ms".into(),
                value: raw.into(),
            })?;
        let config = Self {
            clients: fixture.parse("clients")?,
            every,
            stale: optional("stale")?,
            gapped: optional("gapped")?,
            invalid: optional("invalid")?,
            until: match fixture.get("submit_until_ms") {
                Some(_) => Some(fixture.parse("submit_until_ms")?),
                None => None,
            },
        };
        if config.clients == 0 || config.stale + config.gapped + config.invalid > 1000 {
            return Err(FixtureError::Invalid {
                key: "clients".into(),
                value: format!("{config:?}"),
            });
        }
        Ok(Some(config))
    }
}

/// What a client meant to send; execution decides what actually happens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum TxKind {
    Valid,
    Stale,
    Gapped,
    Invalid,
}

pub struct Clients {
    config: ClientConfig,
    context: ProtocolContext,
    nodes: usize,
    signers: Vec<Ed25519Signer>,
    next_nonce: Vec<u64>,
}

impl Clients {
    pub fn new(config: ClientConfig, context: ProtocolContext, nodes: usize) -> Self {
        Self {
            context,
            nodes,
            signers: (0..config.clients).map(client_signer).collect(),
            next_nonce: vec![0; config.clients],
            config,
        }
    }

    fn kind(&self, rng: &mut Rng) -> TxKind {
        let c = &self.config;
        let r = u32::try_from(rng.below(1000)).unwrap_or(0);
        if r < c.invalid {
            TxKind::Invalid
        } else if r < c.invalid + c.stale {
            TxKind::Stale
        } else if r < c.invalid + c.stale + c.gapped {
            TxKind::Gapped
        } else {
            TxKind::Valid
        }
    }

    /// One transaction of client `i`, and the kind it ended up as (a stale
    /// draw before any nonce was used becomes valid).
    pub fn make(&mut self, i: usize, rng: &mut Rng) -> (TxKind, Transaction) {
        let next = self.next_nonce[i];
        let (kind, nonce) = match self.kind(rng) {
            TxKind::Stale if next > 0 => (TxKind::Stale, rng.below(next)),
            TxKind::Gapped => (TxKind::Gapped, next + 1 + rng.below(3)),
            TxKind::Invalid => (TxKind::Invalid, next),
            _ => (TxKind::Valid, next),
        };
        if kind == TxKind::Valid {
            self.next_nonce[i] += 1;
        }
        // E3.4 replaces this placeholder with the D-52 `Put`/`Delete` body.
        let body = format!("put k{} {}", rng.below(16), rng.next_u64()).into_bytes();
        let mut tx = Transaction::sign(&self.signers[i], &self.context, nonce, body);
        if kind == TxKind::Invalid {
            // Changed after signing: the signature no longer covers the body.
            tx.body.push(b'!');
        }
        (kind, tx)
    }

    pub fn public_key(&self, i: usize) -> sagittarius_types::PublicKeyBytes {
        self.signers[i].public_key()
    }
}

impl Source<Local> for Clients {
    fn next(&mut self, now: u64, rng: &mut Rng) -> Option<(u64, NodeIndex, Local)> {
        let (lo, hi) = self.config.every;
        let delay = rng.range(lo, hi);
        if self.config.until.is_some_and(|u| now + delay >= u) {
            return None;
        }
        let client = usize::try_from(rng.below(self.config.clients as u64)).ok()?;
        let node = usize::try_from(rng.below(self.nodes as u64)).ok()?;
        let (kind, tx) = self.make(client, rng);
        Some((
            delay,
            node,
            Local::Submit {
                client,
                kind,
                tx: tx.to_canonical_bytes(),
            },
        ))
    }
}
