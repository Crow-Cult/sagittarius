//! Node-to-node transport (D-77, D-170).
//!
//! One session per pair of nodes. A node dials every peer it has an address
//! for and accepts any node that proves the chain with its key (D-170): the
//! node, not the transport, decides whose consensus messages count. When
//! both of a pair dial, both keep the session dialed by the lower ID; among
//! sessions dialed by the same side, the newer replaces the older (the
//! dialer restarted). Each peer has:
//!
//! - an outbound queue of encoded frames, bounded, that outlives sessions:
//!   a send into a full queue is dropped and counted (D-58), and frames
//!   queued while the peer is unreachable go out when it reconnects;
//! - an inbound lane of permits: each delivered [`Inbound`] holds one until
//!   the node drops it, and a peer whose lane is exhausted is not read from,
//!   so TCP pushes back on that peer alone;
//! - a dialer with capped exponential backoff and jitter, when this node
//!   has its address.
//!
//! Peers are created as they connect, up to [`Config::max_peers`].
//! Broadcasts go to the audience the node sets (its epoch's validators),
//! or to every peer before it sets one.
//!
//! A frame being written when a session dies is lost, like a message lost
//! before GST in the simulator; the protocol recovers (timeouts, D-69,
//! range sync). There are no acknowledgments.

use std::collections::hash_map::RandomState;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::BuildHasher;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::Duration;

use sagittarius_types::{ConsensusMsg, ValidatorId};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, watch};
use tokio::task::JoinHandle;

use crate::channel::{self, ChannelError, Local, Session};
use crate::frame;

/// Transport settings that are not consensus data.
#[derive(Clone, Debug)]
pub struct Config {
    pub me: ValidatorId,
    pub listen: SocketAddr,
    /// Where to dial each known peer (D-170): any node, any ID.
    pub peers: BTreeMap<ValidatorId, SocketAddr>,
    /// Peers held at once, dialed or accepted; sessions from new nodes
    /// beyond it are refused.
    pub max_peers: usize,
    /// Encoded frames queued per peer.
    pub queue: usize,
    /// Inbound messages per peer the node may hold before that peer is
    /// paused.
    pub lane: usize,
    pub backoff_min: Duration,
    pub backoff_max: Duration,
    /// Limit on connecting plus the handshake.
    pub handshake_timeout: Duration,
}

impl Config {
    pub fn new(me: ValidatorId, listen: SocketAddr) -> Self {
        Self {
            me,
            listen,
            peers: BTreeMap::new(),
            max_peers: 256,
            queue: 1024,
            lane: 256,
            backoff_min: Duration::from_millis(50),
            backoff_max: Duration::from_secs(5),
            handshake_timeout: Duration::from_secs(5),
        }
    }
}

/// A message from an authenticated node. Holding it holds one permit of
/// that node's inbound lane.
#[derive(Debug)]
pub struct Inbound {
    pub from: ValidatorId,
    pub msg: ConsensusMsg,
    _lane: OwnedSemaphorePermit,
}

/// Counters for one peer.
#[derive(Debug, Default)]
pub struct PeerStats {
    connected: AtomicBool,
    sessions: AtomicU64,
    sent: AtomicU64,
    dropped: AtomicU64,
    received: AtomicU64,
    failures: AtomicU64,
    protocol_errors: AtomicU64,
}

/// A snapshot of [`PeerStats`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PeerSnapshot {
    pub connected: bool,
    /// Sessions established.
    pub sessions: u64,
    /// Frames written to a session.
    pub sent: u64,
    /// Frames dropped because the outbound queue was full.
    pub dropped: u64,
    /// Messages delivered to the node.
    pub received: u64,
    /// Failed connects and handshakes.
    pub failures: u64,
    /// Sessions closed for an oversized or undecodable frame, or a
    /// ciphertext that did not authenticate.
    pub protocol_errors: u64,
}

impl PeerStats {
    fn snapshot(&self) -> PeerSnapshot {
        let get = |a: &AtomicU64| a.load(Ordering::Relaxed);
        PeerSnapshot {
            connected: self.connected.load(Ordering::Relaxed),
            sessions: get(&self.sessions),
            sent: get(&self.sent),
            dropped: get(&self.dropped),
            received: get(&self.received),
            failures: get(&self.failures),
            protocol_errors: get(&self.protocol_errors),
        }
    }

    fn bump(a: &AtomicU64) {
        a.fetch_add(1, Ordering::Relaxed);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendError {
    UnknownPeer,
    /// The peer's queue is full; the message was dropped (D-58).
    Full,
    /// The message exceeds its frame cap (a local bug, never sent).
    TooLarge,
    ShutDown,
}

struct Peer {
    queue: mpsc::Sender<Arc<[u8]>>,
    accept: mpsc::Sender<Session>,
    stats: Arc<PeerStats>,
    /// This node has the peer's address and dials it.
    dials: bool,
}

/// What the peer tasks, the accept loop and the node share.
struct Shared {
    local: Local,
    config: Config,
    peers: Mutex<BTreeMap<ValidatorId, Peer>>,
    tasks: Mutex<Vec<JoinHandle<()>>>,
    inbound: mpsc::Sender<Inbound>,
    stop: watch::Receiver<bool>,
    /// Inbound sessions refused: failed handshakes, or new nodes beyond
    /// `max_peers`.
    refused: AtomicU64,
    /// Whom broadcasts reach; every peer while `None`. Its members are
    /// admitted even when the table is full.
    audience: RwLock<Option<BTreeSet<ValidatorId>>>,
}

impl Shared {
    fn peers(&self) -> std::sync::MutexGuard<'_, BTreeMap<ValidatorId, Peer>> {
        self.peers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The peer `id`, started (dialing `dial` if given) when new. `None`
    /// for this node itself, or when the table is full.
    fn peer(
        self: &Arc<Self>,
        id: ValidatorId,
        dial: Option<SocketAddr>,
    ) -> Option<mpsc::Sender<Session>> {
        if id == self.config.me {
            return None;
        }
        let mut peers = self.peers();
        if let Some(peer) = peers.get(&id) {
            return Some(peer.accept.clone());
        }
        if peers.len() >= self.config.max_peers.max(1) {
            // Make room by dropping a disconnected peer that only dialed in
            // and is not in the audience; dropping its queue and accept
            // senders ends its task.
            let audience = self.audience.read().unwrap_or_else(PoisonError::into_inner);
            let protected = |id: &ValidatorId| audience.as_ref().is_some_and(|a| a.contains(id));
            let idle = peers
                .iter()
                .find(|(pid, p)| {
                    !p.dials && !p.stats.connected.load(Ordering::Relaxed) && !protected(pid)
                })
                .map(|(pid, _)| *pid);
            match idle {
                Some(old) => {
                    peers.remove(&old);
                }
                None if protected(&id) => {}
                None => return None,
            }
        }
        let (queue_tx, queue_rx) = mpsc::channel(self.config.queue.max(1));
        let (accept_tx, accept_rx) = mpsc::channel(1);
        let stats = Arc::new(PeerStats::default());
        let task = PeerTask {
            id,
            dial,
            shared: Arc::clone(self),
            queue: queue_rx,
            accept: accept_rx,
            lane: Arc::new(Semaphore::new(self.config.lane.max(1))),
            stats: Arc::clone(&stats),
            stop: self.stop.clone(),
        };
        self.tasks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(tokio::spawn(task.run()));
        peers.insert(
            id,
            Peer {
                queue: queue_tx,
                accept: accept_tx.clone(),
                stats,
                dials: dial.is_some(),
            },
        );
        Some(accept_tx)
    }
}

pub struct Transport {
    local_addr: SocketAddr,
    shared: Arc<Shared>,
    limits: frame::FrameLimits,
    shutdown: watch::Sender<bool>,
    listener: Option<JoinHandle<()>>,
}

impl Transport {
    /// Binds `config.listen` and starts a task per peer with an address.
    ///
    /// # Errors
    ///
    /// If the listener cannot bind.
    pub async fn start(
        local: Local,
        config: Config,
    ) -> std::io::Result<(Self, mpsc::Receiver<Inbound>)> {
        let listener = TcpListener::bind(config.listen).await?;
        let local_addr = listener.local_addr()?;
        let limits = local.limits;
        let (shutdown, stop) = watch::channel(false);
        let (inbound_tx, inbound_rx) = mpsc::channel(config.lane.max(1) * 8);
        let dial: Vec<(ValidatorId, SocketAddr)> =
            config.peers.iter().map(|(id, addr)| (*id, *addr)).collect();
        let shared = Arc::new(Shared {
            local,
            config,
            peers: Mutex::new(BTreeMap::new()),
            tasks: Mutex::new(Vec::new()),
            inbound: inbound_tx,
            stop: stop.clone(),
            refused: AtomicU64::new(0),
            audience: RwLock::new(None),
        });
        for (id, addr) in dial {
            let _ = shared.peer(id, Some(addr));
        }
        let listener = tokio::spawn(accept_loop(listener, Arc::clone(&shared), stop));
        Ok((
            Self {
                local_addr,
                shared,
                limits,
                shutdown,
                listener: Some(listener),
            },
            inbound_rx,
        ))
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    fn encode(&self, msg: &ConsensusMsg) -> Result<Arc<[u8]>, SendError> {
        let bytes = frame::encode(msg);
        let cap = self.limits.cap(bytes[4]).unwrap_or(0);
        if (bytes.len() - 4) as u64 > cap {
            return Err(SendError::TooLarge);
        }
        Ok(bytes.into())
    }

    fn enqueue(peer: &Peer, frame: Arc<[u8]>) -> Result<(), SendError> {
        peer.queue.try_send(frame).map_err(|e| match e {
            mpsc::error::TrySendError::Full(_) => {
                PeerStats::bump(&peer.stats.dropped);
                SendError::Full
            }
            mpsc::error::TrySendError::Closed(_) => SendError::ShutDown,
        })
    }

    /// Queues `msg` for `to` without waiting.
    ///
    /// # Errors
    ///
    /// See [`SendError`].
    pub fn send(&self, to: &ValidatorId, msg: &ConsensusMsg) -> Result<(), SendError> {
        let frame = self.encode(msg)?;
        let peers = self.shared.peers();
        let peer = peers.get(to).ok_or(SendError::UnknownPeer)?;
        Self::enqueue(peer, frame)
    }

    /// Sets whom broadcasts reach (D-170): this node's epoch's validators.
    pub fn set_audience(&self, ids: impl IntoIterator<Item = ValidatorId>) {
        let ids = ids.into_iter().filter(|id| *id != self.shared.config.me);
        *self
            .shared
            .audience
            .write()
            .unwrap_or_else(PoisonError::into_inner) = Some(ids.collect());
    }

    /// Queues `msg` for every peer in the audience; returns how many queues
    /// were full or missing.
    ///
    /// # Errors
    ///
    /// If the message exceeds its frame cap.
    pub fn broadcast(&self, msg: &ConsensusMsg) -> Result<usize, SendError> {
        let frame = self.encode(msg)?;
        let peers = self.shared.peers();
        let audience = self
            .shared
            .audience
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        Ok(match audience.as_ref() {
            None => peers
                .values()
                .filter(|p| Self::enqueue(p, Arc::clone(&frame)).is_err())
                .count(),
            Some(ids) => ids
                .iter()
                .filter(|id| {
                    peers
                        .get(id)
                        .is_none_or(|p| Self::enqueue(p, Arc::clone(&frame)).is_err())
                })
                .count(),
        })
    }

    pub fn stats(&self, peer: &ValidatorId) -> Option<PeerSnapshot> {
        self.shared.peers().get(peer).map(|p| p.stats.snapshot())
    }

    /// Peers with a live session, in ID order.
    pub fn connected(&self) -> Vec<ValidatorId> {
        self.shared
            .peers()
            .iter()
            .filter(|(_, p)| p.stats.connected.load(Ordering::Relaxed))
            .map(|(id, _)| *id)
            .collect()
    }

    /// Inbound sessions refused: failed handshakes (another chain, a key
    /// that does not sign for its Noise key), or new nodes beyond
    /// `max_peers`.
    pub fn refused(&self) -> u64 {
        self.shared.refused.load(Ordering::Relaxed)
    }

    /// Stops every task and closes every session.
    pub async fn shutdown(mut self) {
        let _ = self.shutdown.send(true);
        if let Some(listener) = self.listener.take() {
            let _ = listener.await;
        }
        let tasks = std::mem::take(
            &mut *self
                .shared
                .tasks
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        for task in tasks {
            let _ = task.await;
        }
    }
}

/// Dropping the transport (as when its node's task is aborted) signals
/// every peer task and the listener to stop, as [`Transport::shutdown`] does
/// without waiting: sessions close and the address is released shortly after.
impl Drop for Transport {
    fn drop(&mut self) {
        let _ = self.shutdown.send(true);
    }
}

async fn accept_loop(listener: TcpListener, shared: Arc<Shared>, mut stop: watch::Receiver<bool>) {
    loop {
        let stream = tokio::select! {
            _ = stop.changed() => return,
            r = listener.accept() => match r {
                Ok((stream, _)) => stream,
                Err(_) => continue,
            },
        };
        let shared = Arc::clone(&shared);
        tokio::spawn(async move {
            let _ = stream.set_nodelay(true);
            let session = tokio::time::timeout(
                shared.config.handshake_timeout,
                channel::respond(stream, &shared.local),
            )
            .await;
            let Ok(Ok(session)) = session else {
                shared.refused.fetch_add(1, Ordering::Relaxed);
                return;
            };
            match shared.peer(session.peer, None) {
                Some(tx) => {
                    let _ = tx.send(session).await;
                }
                None => {
                    shared.refused.fetch_add(1, Ordering::Relaxed);
                }
            }
        });
    }
}

struct PeerTask {
    id: ValidatorId,
    /// The address to dial, when this node has one.
    dial: Option<SocketAddr>,
    shared: Arc<Shared>,
    queue: mpsc::Receiver<Arc<[u8]>>,
    accept: mpsc::Receiver<Session>,
    lane: Arc<Semaphore>,
    stats: Arc<PeerStats>,
    stop: watch::Receiver<bool>,
}

/// `min · 2^attempt`, capped at `max`, scaled by a random factor in
/// `[0.5, 1)`.
fn backoff(min: Duration, max: Duration, attempt: u32) -> Duration {
    let base = min.saturating_mul(1u32 << attempt.min(16)).min(max);
    let random = RandomState::new().hash_one(attempt) % 1000;
    base.mul_f64(0.5 + 0.0005 * f64::from(u32::try_from(random).unwrap_or(0)))
}

/// Dials `addr` and expects node `id` there.
async fn connect(
    shared: Arc<Shared>,
    id: ValidatorId,
    addr: SocketAddr,
) -> Result<Session, ChannelError> {
    let work = async {
        let stream = TcpStream::connect(addr).await?;
        let _ = stream.set_nodelay(true);
        channel::initiate(stream, &shared.local, id).await
    };
    tokio::time::timeout(shared.config.handshake_timeout, work)
        .await
        .unwrap_or_else(|_| Err(ChannelError::Io(std::io::ErrorKind::TimedOut.into())))
}

/// Whether, between `me` and `peer`, a session dialed by `newer` replaces the
/// current one dialed by `current` (D-170): the lower ID's dial wins, and
/// among one side's dials the newer.
fn replaces(me: ValidatorId, peer: ValidatorId, current: Dialer, newer: Dialer) -> bool {
    let lower = if me < peer { Dialer::Me } else { Dialer::Peer };
    newer == current || newer == lower
}

/// Which side dialed a session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dialer {
    Me,
    Peer,
}

impl PeerTask {
    fn stopped(&self) -> bool {
        *self.stop.borrow()
    }

    fn me(&self) -> ValidatorId {
        self.shared.config.me
    }

    fn replaces(&self, current: Dialer, newer: Dialer) -> bool {
        replaces(self.me(), self.id, current, newer)
    }

    /// The next session: dialed with backoff when this node has the
    /// address, or accepted, whichever comes first. `None` on shutdown.
    async fn next_session(&mut self) -> Option<(Session, Dialer)> {
        let mut attempt = 0u32;
        loop {
            if self.stopped() {
                return None;
            }
            let mut stop = self.stop.clone();
            let Some(addr) = self.dial else {
                return tokio::select! {
                    _ = stop.changed() => None,
                    s = self.accept.recv() => s.map(|s| (s, Dialer::Peer)),
                };
            };
            // The lower ID dials first; the higher waits a moment for that
            // dial, and dials only when it does not come, as when the
            // lower node has no address for this one (D-170).
            if self.me() > self.id {
                let config = &self.shared.config;
                let grace = config.backoff_max.min(Duration::from_secs(1));
                tokio::select! {
                    _ = stop.changed() => return None,
                    s = self.accept.recv() => return s.map(|s| (s, Dialer::Peer)),
                    () = tokio::time::sleep(grace) => {}
                }
            }
            let dialing = connect(Arc::clone(&self.shared), self.id, addr);
            let dialed = tokio::select! {
                _ = stop.changed() => return None,
                s = self.accept.recv() => return s.map(|s| (s, Dialer::Peer)),
                r = dialing => r,
            };
            if let Ok(session) = dialed {
                return Some((session, Dialer::Me));
            }
            PeerStats::bump(&self.stats.failures);
            let config = &self.shared.config;
            let wait = backoff(config.backoff_min, config.backoff_max, attempt);
            attempt = attempt.saturating_add(1);
            tokio::select! {
                _ = stop.changed() => return None,
                s = self.accept.recv() => return s.map(|s| (s, Dialer::Peer)),
                () = tokio::time::sleep(wait) => {}
            }
        }
    }

    async fn run(mut self) {
        let mut next = self.next_session().await;
        while let Some((session, dialer)) = next.take() {
            PeerStats::bump(&self.stats.sessions);
            self.stats.connected.store(true, Ordering::Relaxed);
            let Session {
                reader, mut writer, ..
            } = session;
            let mut reading = tokio::spawn(read_loop(
                reader,
                self.id,
                self.shared.inbound.clone(),
                Arc::clone(&self.lane),
                Arc::clone(&self.stats),
            ));
            let mut stop = self.stop.clone();
            loop {
                tokio::select! {
                    _ = stop.changed() => break,
                    _ = &mut reading => break,
                    newer = self.accept.recv() => {
                        let Some(newer) = newer else { break };
                        // The peer dialed again: it restarted, or both
                        // sides dialed at once.
                        if self.replaces(dialer, Dialer::Peer) {
                            next = Some((newer, Dialer::Peer));
                            break;
                        }
                    }
                    frame = self.queue.recv() => {
                        let Some(frame) = frame else { break };
                        if writer.send(&frame).await.is_err() {
                            break;
                        }
                        PeerStats::bump(&self.stats.sent);
                    }
                }
            }
            reading.abort();
            // Close the socket now, not when the next session arrives.
            drop(writer);
            self.stats.connected.store(false, Ordering::Relaxed);
            if next.is_none() {
                next = self.next_session().await;
            }
        }
    }
}

async fn read_loop(
    mut reader: channel::Reader,
    from: ValidatorId,
    inbound: mpsc::Sender<Inbound>,
    lane: Arc<Semaphore>,
    stats: Arc<PeerStats>,
) {
    loop {
        let msg = match reader.next().await {
            Ok(msg) => msg,
            Err(ChannelError::Io(_)) => return,
            Err(_) => {
                PeerStats::bump(&stats.protocol_errors);
                return;
            }
        };
        let Ok(permit) = Arc::clone(&lane).acquire_owned().await else {
            return;
        };
        let delivered = Inbound {
            from,
            msg,
            _lane: permit,
        };
        if inbound.send(delivered).await.is_err() {
            return;
        }
        PeerStats::bump(&stats.received);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sagittarius_types::Digest;

    /// D-170: both sides of a pair keep the session the lower ID dialed,
    /// and a side's newer dial replaces its older one.
    #[test]
    fn the_lower_ids_dial_wins_and_newer_dials_replace() {
        let (low, high) = (
            ValidatorId::new(Digest::new([1; 32])),
            ValidatorId::new(Digest::new([2; 32])),
        );
        // At the lower node: its own dial stays against the higher's.
        assert!(!replaces(low, high, Dialer::Me, Dialer::Peer));
        assert!(replaces(low, high, Dialer::Peer, Dialer::Me));
        // At the higher node: the lower's dial replaces its own.
        assert!(replaces(high, low, Dialer::Me, Dialer::Peer));
        assert!(!replaces(high, low, Dialer::Peer, Dialer::Me));
        // A newer session from the same side always replaces (a restart).
        for (a, b) in [(low, high), (high, low)] {
            for d in [Dialer::Me, Dialer::Peer] {
                assert!(replaces(a, b, d, d));
            }
        }
    }
}
