//! Seeded clients (D-53): each signs D-17 transactions with D-52 bodies and
//! its own key. A client sends to a home node, so its transactions queue in
//! order; it moves to another node when its home is down. Configured shares
//! are stale (an old nonce), gapped (skips ahead), invalid (fails the
//! signature check), malformed (signed, in sequence, but the body does not
//! decode), and duplicates (the last transaction again, to another node).
//!
//! A client reads its account's nonce from its home node's executor, as a
//! wallet would query a node. When that nonce has not moved for `resync_ms`
//! while the client is ahead of it (its transactions were lost with a
//! crashed queue, or dropped as gapped), it rewinds to the applied nonce and
//! resends from there.

use std::str::FromStr;

use sagittarius_crypto::Ed25519Signer;
use sagittarius_execution::{Body, Op};
use sagittarius_types::{AccountId, Encode, ProtocolContext, Transaction, account_id};

use super::consensus::{ConsensusNode, Local};
use crate::cluster::{Source, View};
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
    pub malformed: u32,
    pub duplicate: u32,
    /// How long a client waits for its applied nonce to move before
    /// rewinding to it.
    pub resync_ms: u64,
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
            malformed: 0,
            duplicate: 0,
            resync_ms: 2_000,
            until: None,
        }
    }

    /// Every share at `each` per mille.
    #[must_use]
    pub fn mixed(self, each: u32) -> Self {
        Self {
            stale: each,
            gapped: each,
            invalid: each,
            malformed: each,
            duplicate: each,
            ..self
        }
    }

    fn faulty(&self) -> u32 {
        self.stale + self.gapped + self.invalid + self.malformed + self.duplicate
    }

    /// Reads `clients`, `submit_ms = lo..hi`, and optional per-mille shares
    /// `stale`, `gapped`, `invalid`, `malformed`, `duplicate`, plus
    /// `resync_ms` and `submit_until_ms`. `None` without `clients`.
    pub fn from_fixture(fixture: &Fixture) -> Result<Option<Self>, FixtureError> {
        if fixture.get("clients").is_none() {
            return Ok(None);
        }
        let share = |key: &str| -> Result<u32, FixtureError> {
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
            stale: share("stale")?,
            gapped: share("gapped")?,
            invalid: share("invalid")?,
            malformed: share("malformed")?,
            duplicate: share("duplicate")?,
            resync_ms: match fixture.get("resync_ms") {
                Some(_) => fixture.parse("resync_ms")?,
                None => 2_000,
            },
            until: match fixture.get("submit_until_ms") {
                Some(_) => Some(fixture.parse("submit_until_ms")?),
                None => None,
            },
        };
        if config.clients == 0 || config.faulty() > 1000 {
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
    Malformed,
    Duplicate,
}

struct Client {
    signer: Ed25519Signer,
    account: AccountId,
    home: Option<NodeIndex>,
    next_nonce: u64,
    seen_applied: u64,
    progress_at: u64,
    last: Option<Vec<u8>>,
}

pub struct Clients {
    config: ClientConfig,
    context: ProtocolContext,
    /// Orders on the exchange (D-126) instead of key-value operations.
    exchange: bool,
    members: Vec<Client>,
    /// Rewinds performed, over all clients.
    pub resyncs: u64,
}

impl Clients {
    pub fn new(config: ClientConfig, context: ProtocolContext) -> Self {
        let clients = (0..config.clients)
            .map(|i| {
                let signer = client_signer(i);
                let account = account_id(&sagittarius_crypto::Blake3Hasher, &signer.public_key());
                Client {
                    signer,
                    account,
                    home: None,
                    next_nonce: 0,
                    seen_applied: 0,
                    progress_at: 0,
                    last: None,
                }
            })
            .collect();
        Self {
            config,
            context,
            exchange: false,
            members: clients,
            resyncs: 0,
        }
    }

    /// Sends exchange orders, cancels, transfers and mints (D-126).
    #[must_use]
    pub fn for_exchange(mut self) -> Self {
        self.exchange = true;
        self
    }

    pub fn public_key(&self, i: usize) -> sagittarius_types::PublicKeyBytes {
        self.members[i].signer.public_key()
    }

    pub fn account(&self, i: usize) -> AccountId {
        self.members[i].account
    }

    pub fn next_nonce(&self, i: usize) -> u64 {
        self.members[i].next_nonce
    }

    /// Draws a kind by the configured shares.
    pub fn draw(&self, rng: &mut Rng) -> TxKind {
        let c = &self.config;
        let r = u32::try_from(rng.below(1000)).unwrap_or(0);
        let shares = [
            (c.invalid, TxKind::Invalid),
            (c.stale, TxKind::Stale),
            (c.gapped, TxKind::Gapped),
            (c.malformed, TxKind::Malformed),
            (c.duplicate, TxKind::Duplicate),
        ];
        let mut acc = 0;
        for (share, kind) in shares {
            acc += share;
            if r < acc {
                return kind;
            }
        }
        TxKind::Valid
    }

    /// A transaction of `kind` from client `i`, and the kind it ended up as
    /// (a stale draw before any nonce was used, or a duplicate, is valid).
    pub fn make(&mut self, i: usize, kind: TxKind, rng: &mut Rng) -> (TxKind, Transaction) {
        let exchange = self.exchange.then(|| {
            let accounts: Vec<AccountId> = self.members.iter().map(|m| m.account).collect();
            move |rng: &mut Rng| order_body(rng, &accounts)
        });
        let client = &mut self.members[i];
        let next = client.next_nonce;
        let (kind, nonce) = match kind {
            TxKind::Stale if next > 0 => (TxKind::Stale, rng.below(next)),
            TxKind::Gapped => (TxKind::Gapped, next + 1 + rng.below(3)),
            TxKind::Invalid => (TxKind::Invalid, next),
            TxKind::Malformed => (TxKind::Malformed, next),
            _ => (TxKind::Valid, next),
        };
        if matches!(kind, TxKind::Valid | TxKind::Malformed) {
            client.next_nonce += 1;
        }
        let body = if kind == TxKind::Malformed {
            // Correctly signed and sequenced, but not a valid body.
            vec![0xff; 3]
        } else if let Some(order) = exchange {
            order(rng)
        } else {
            body(rng).to_canonical_bytes()
        };
        let mut tx = Transaction::sign(&client.signer, &self.context, nonce, body);
        if kind == TxKind::Invalid {
            // Changed after signing: the signature no longer covers the body.
            tx.body.push(b'!');
        }
        (kind, tx)
    }

    /// Updates client `i`'s view of its applied nonce and rewinds if stuck.
    fn observe(&mut self, i: usize, now: u64, applied: u64) {
        let resync = self.config.resync_ms;
        let client = &mut self.members[i];
        if applied > client.seen_applied || client.progress_at == 0 {
            client.seen_applied = applied;
            client.progress_at = now.max(1);
        }
        if applied > client.next_nonce {
            client.next_nonce = applied;
        } else if client.next_nonce > applied && now >= client.progress_at + resync {
            client.next_nonce = applied;
            client.progress_at = now;
            self.resyncs += 1;
        }
    }
}

/// One to three operations on 16 keys: mostly puts of 8 random bytes.
fn body(rng: &mut Rng) -> Body {
    let n = rng.range(1, 3);
    Body::new(
        (0..n)
            .map(|_| {
                let key = format!("k{}", rng.below(16)).into_bytes();
                if rng.chance(200) {
                    Op::Delete { key }
                } else {
                    Op::Put {
                        key,
                        value: rng.next_u64().to_be_bytes().to_vec(),
                    }
                }
            })
            .collect(),
    )
}

/// One or two exchange actions around a middle of 100 ticks: mostly
/// orders of every type, some cancels of guessed order IDs (mostly
/// unknown), transfers to other clients, and mints (only client 0's
/// succeed).
fn order_body(rng: &mut Rng, accounts: &[AccountId]) -> Vec<u8> {
    use sagittarius_orderbook::{Action, DEVNET_MARKET, OrderId, Side, Tif};
    let n = rng.range(1, 2);
    let actions = (0..n)
        .map(|_| match rng.below(20) {
            0..14 => Action::Place {
                market: DEVNET_MARKET,
                side: if rng.chance(500) {
                    Side::Bid
                } else {
                    Side::Ask
                },
                price: rng.range(95, 105),
                size: rng.range(1, 4),
                tif: match rng.below(3) {
                    0 => Tif::Gtc,
                    1 => Tif::Ioc,
                    _ => Tif::PostOnly,
                },
            },
            14..17 => Action::Cancel {
                market: DEVNET_MARKET,
                order: OrderId::new(
                    rng.range(1, 60),
                    u32::try_from(rng.below(4)).unwrap_or(0),
                    u16::try_from(rng.below(2)).unwrap_or(0),
                ),
            },
            17..19 => Action::Transfer {
                asset: sagittarius_orderbook::DEVNET_USDC,
                to: *rng.pick(accounts).unwrap_or(&accounts[0]),
                amount: rng.range(1, 1_000),
            },
            _ => Action::Mint {
                asset: sagittarius_orderbook::DEVNET_BTC,
                to: *rng.pick(accounts).unwrap_or(&accounts[0]),
                amount: rng.range(1, 1_000),
            },
        })
        .collect();
    sagittarius_orderbook::Body::new(actions).to_canonical_bytes()
}

fn pick_up<N>(view: &View<'_, N>, rng: &mut Rng, except: Option<NodeIndex>) -> NodeIndex {
    let up: Vec<NodeIndex> = (0..view.len())
        .filter(|&j| view.is_up(j) && Some(j) != except)
        .collect();
    match rng.pick(&up) {
        Some(&j) => j,
        None => usize::try_from(rng.below(view.len() as u64)).unwrap_or(0),
    }
}

impl<'a> Source<ConsensusNode<'a>> for Clients {
    fn next(
        &mut self,
        now: u64,
        rng: &mut Rng,
        view: View<'_, ConsensusNode<'a>>,
    ) -> Option<(u64, NodeIndex, Local)> {
        let (lo, hi) = self.config.every;
        let delay = rng.range(lo, hi);
        if self.config.until.is_some_and(|u| now + delay >= u) || view.is_empty() {
            return None;
        }
        let i = usize::try_from(rng.below(self.members.len() as u64)).ok()?;
        let home = match self.members[i].home {
            Some(h) if view.is_up(h) => h,
            _ => pick_up(&view, rng, None),
        };
        self.members[i].home = Some(home);
        let applied = view.node(home).executor.nonce(&self.members[i].account);
        self.observe(i, now, applied);
        let kind = self.draw(rng);
        if kind == TxKind::Duplicate
            && let Some(last) = self.members[i].last.clone()
        {
            let other = pick_up(&view, rng, Some(home));
            return Some((
                delay,
                other,
                Local::Submit {
                    client: i,
                    kind,
                    tx: last,
                },
            ));
        }
        let (kind, tx) = self.make(i, kind, rng);
        let tx = tx.to_canonical_bytes();
        if kind == TxKind::Valid {
            self.members[i].last = Some(tx.clone());
        }
        Some((
            delay,
            home,
            Local::Submit {
                client: i,
                kind,
                tx,
            },
        ))
    }
}
