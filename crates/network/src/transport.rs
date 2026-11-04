//! Validator-to-validator transport (D-77).
//!
//! One session per validator pair: the lower validator ID dials, the higher
//! accepts (a newer accepted session replaces the old one, as after the
//! dialer restarts). Each peer has:
//!
//! - an outbound queue of encoded frames, bounded, that outlives sessions:
//!   a send into a full queue is dropped and counted (D-58), and frames
//!   queued while the peer is unreachable go out when it reconnects;
//! - an inbound lane of permits: each delivered [`Inbound`] holds one until
//!   the node drops it, and a peer whose lane is exhausted is not read from,
//!   so TCP pushes back on that peer alone;
//! - a dialer with capped exponential backoff and jitter.
//!
//! A frame being written when a session dies is lost, like a message lost
//! before GST in the simulator; the protocol recovers (timeouts, D-69,
//! range sync). There are no acknowledgments.

use std::collections::BTreeMap;
use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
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
    /// Where to dial each validator with a higher ID than `me`.
    pub peers: BTreeMap<ValidatorId, SocketAddr>,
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
            queue: 1024,
            lane: 256,
            backoff_min: Duration::from_millis(50),
            backoff_max: Duration::from_secs(5),
            handshake_timeout: Duration::from_secs(5),
        }
    }
}

/// A message from an authenticated validator. Holding it holds one permit
/// of that validator's inbound lane.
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
    stats: Arc<PeerStats>,
}

pub struct Transport {
    local_addr: SocketAddr,
    peers: BTreeMap<ValidatorId, Peer>,
    limits: frame::FrameLimits,
    shutdown: watch::Sender<bool>,
    tasks: Vec<JoinHandle<()>>,
    /// Inbound sessions refused (unknown, or not allowed to dial us).
    refused: Arc<AtomicU64>,
}

impl Transport {
    /// Binds `config.listen` and starts a task per peer.
    ///
    /// # Errors
    ///
    /// If the listener cannot bind, or `config.me` is not a validator.
    pub async fn start(
        local: Local,
        config: Config,
    ) -> std::io::Result<(Self, mpsc::Receiver<Inbound>)> {
        let others: Vec<ValidatorId> = local
            .set
            .validators()
            .iter()
            .map(sagittarius_types::Validator::id)
            .filter(|id| *id != config.me)
            .collect();
        if others.len() == local.set.len() {
            return Err(std::io::Error::other("this node is not a validator"));
        }
        let listener = TcpListener::bind(config.listen).await?;
        let local_addr = listener.local_addr()?;
        let limits = local.limits;
        let local = Arc::new(local);
        let config = Arc::new(config);
        let (shutdown, stop) = watch::channel(false);
        let (inbound_tx, inbound_rx) = mpsc::channel(config.lane.max(1) * others.len().max(1));
        let mut peers = BTreeMap::new();
        let mut accepts = BTreeMap::new();
        let mut tasks = Vec::new();
        for id in others {
            let (queue_tx, queue_rx) = mpsc::channel(config.queue.max(1));
            let (accept_tx, accept_rx) = mpsc::channel(1);
            let stats = Arc::new(PeerStats::default());
            let dial = config.me < id;
            if !dial {
                accepts.insert(id, accept_tx);
            }
            let task = PeerTask {
                id,
                dial: if dial {
                    config.peers.get(&id).copied()
                } else {
                    None
                },
                local: Arc::clone(&local),
                config: Arc::clone(&config),
                queue: queue_rx,
                accept: accept_rx,
                inbound: inbound_tx.clone(),
                lane: Arc::new(Semaphore::new(config.lane.max(1))),
                stats: Arc::clone(&stats),
                stop: stop.clone(),
            };
            tasks.push(tokio::spawn(task.run()));
            peers.insert(
                id,
                Peer {
                    queue: queue_tx,
                    stats,
                },
            );
        }
        let refused = Arc::new(AtomicU64::new(0));
        tasks.push(tokio::spawn(accept_loop(
            listener,
            Arc::clone(&local),
            Arc::clone(&config),
            accepts,
            Arc::clone(&refused),
            stop,
        )));
        Ok((
            Self {
                local_addr,
                peers,
                limits,
                shutdown,
                tasks,
                refused,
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
        let peer = self.peers.get(to).ok_or(SendError::UnknownPeer)?;
        Self::enqueue(peer, self.encode(msg)?)
    }

    /// Queues `msg` for every other validator; returns how many queues
    /// were full.
    ///
    /// # Errors
    ///
    /// If the message exceeds its frame cap.
    pub fn broadcast(&self, msg: &ConsensusMsg) -> Result<usize, SendError> {
        let frame = self.encode(msg)?;
        Ok(self
            .peers
            .values()
            .filter(|p| Self::enqueue(p, Arc::clone(&frame)).is_err())
            .count())
    }

    pub fn stats(&self, peer: &ValidatorId) -> Option<PeerSnapshot> {
        self.peers.get(peer).map(|p| p.stats.snapshot())
    }

    /// Inbound sessions refused: unknown keys, wrong chain, or a validator
    /// that should have been dialed instead.
    pub fn refused(&self) -> u64 {
        self.refused.load(Ordering::Relaxed)
    }

    /// Stops every task and closes every session.
    pub async fn shutdown(mut self) {
        let _ = self.shutdown.send(true);
        for task in std::mem::take(&mut self.tasks) {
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

async fn accept_loop(
    listener: TcpListener,
    local: Arc<Local>,
    config: Arc<Config>,
    accepts: BTreeMap<ValidatorId, mpsc::Sender<Session>>,
    refused: Arc<AtomicU64>,
    mut stop: watch::Receiver<bool>,
) {
    let accepts = Arc::new(accepts);
    loop {
        let stream = tokio::select! {
            _ = stop.changed() => return,
            r = listener.accept() => match r {
                Ok((stream, _)) => stream,
                Err(_) => continue,
            },
        };
        let (local, config, accepts, refused) = (
            Arc::clone(&local),
            Arc::clone(&config),
            Arc::clone(&accepts),
            Arc::clone(&refused),
        );
        tokio::spawn(async move {
            let _ = stream.set_nodelay(true);
            let session =
                tokio::time::timeout(config.handshake_timeout, channel::respond(stream, &local))
                    .await;
            let Ok(Ok(session)) = session else {
                refused.fetch_add(1, Ordering::Relaxed);
                return;
            };
            // Only the lower ID dials (D-77).
            match accepts.get(&session.peer) {
                Some(tx) if session.peer < config.me => {
                    let _ = tx.send(session).await;
                }
                _ => {
                    refused.fetch_add(1, Ordering::Relaxed);
                }
            }
        });
    }
}

struct PeerTask {
    id: ValidatorId,
    /// The address to dial, when this node dials the peer.
    dial: Option<SocketAddr>,
    local: Arc<Local>,
    config: Arc<Config>,
    queue: mpsc::Receiver<Arc<[u8]>>,
    accept: mpsc::Receiver<Session>,
    inbound: mpsc::Sender<Inbound>,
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

impl PeerTask {
    fn stopped(&self) -> bool {
        *self.stop.borrow()
    }

    async fn connect(&self, addr: SocketAddr) -> Result<Session, ChannelError> {
        let work = async {
            let stream = TcpStream::connect(addr).await?;
            let _ = stream.set_nodelay(true);
            channel::initiate(stream, &self.local, self.id).await
        };
        tokio::time::timeout(self.config.handshake_timeout, work)
            .await
            .unwrap_or_else(|_| Err(ChannelError::Io(std::io::ErrorKind::TimedOut.into())))
    }

    /// The next session: dialed with backoff, or accepted. `None` on
    /// shutdown.
    async fn next_session(&mut self) -> Option<Session> {
        let mut attempt = 0u32;
        loop {
            if self.stopped() {
                return None;
            }
            let Some(addr) = self.dial else {
                let mut stop = self.stop.clone();
                return tokio::select! {
                    _ = stop.changed() => None,
                    s = self.accept.recv() => s,
                };
            };
            if let Ok(session) = self.connect(addr).await {
                return Some(session);
            }
            PeerStats::bump(&self.stats.failures);
            let wait = backoff(self.config.backoff_min, self.config.backoff_max, attempt);
            attempt = attempt.saturating_add(1);
            let mut stop = self.stop.clone();
            tokio::select! {
                _ = stop.changed() => return None,
                () = tokio::time::sleep(wait) => {}
            }
        }
    }

    async fn run(mut self) {
        let mut next = self.next_session().await;
        while let Some(session) = next.take() {
            PeerStats::bump(&self.stats.sessions);
            self.stats.connected.store(true, Ordering::Relaxed);
            let Session {
                reader, mut writer, ..
            } = session;
            let mut reading = tokio::spawn(read_loop(
                reader,
                self.id,
                self.inbound.clone(),
                Arc::clone(&self.lane),
                Arc::clone(&self.stats),
            ));
            let mut stop = self.stop.clone();
            let accepting = self.dial.is_none();
            loop {
                tokio::select! {
                    _ = stop.changed() => break,
                    _ = &mut reading => break,
                    newer = self.accept.recv(), if accepting => {
                        // The dialer reconnected: the old session is stale.
                        next = newer;
                        break;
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
