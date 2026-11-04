//! N nodes on one virtual clock: delivery, node-local events, external
//! events (clients), crashes, bounded per-sender lanes (D-58), an event
//! budget, and the trace digest chain.

use std::collections::BTreeMap;

use crate::network::Network;
use crate::node::{Action, Ctx, NodeEvent, NodeIndex, SimNode, TimerHandle};
use crate::rng::Rng;
use crate::scheduler::{Key, Scheduler};
use crate::trace::Trace;

/// In-flight messages allowed per `(sender, receiver)` lane by default.
pub const DEFAULT_LANE_CAPACITY: usize = 1024;

/// A node and its lifecycle.
pub struct Slot<N> {
    pub node: N,
    pub up: bool,
    incarnation: u64,
    rng: Rng,
}

/// Events from outside the cluster, such as clients submitting
/// transactions (D-53). Pulled one at a time, so a source can be endless.
pub trait Source<N: SimNode> {
    /// The next event: its delay from `now`, the node it goes to, and the
    /// event. `None` when the source is exhausted. `view` shows the nodes as
    /// they are now, as a client would see them through queries.
    fn next(
        &mut self,
        now: u64,
        rng: &mut Rng,
        view: View<'_, N>,
    ) -> Option<(u64, NodeIndex, N::Local)>;
}

/// Read-only access to the nodes, for sources.
pub struct View<'a, N> {
    slots: &'a [Slot<N>],
}

impl<N> View<'_, N> {
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    pub fn node(&self, i: NodeIndex) -> &N {
        &self.slots[i].node
    }

    pub fn is_up(&self, i: NodeIndex) -> bool {
        self.slots[i].up
    }
}

enum Envelope<M, L> {
    Message {
        to: NodeIndex,
        from: NodeIndex,
        msg: M,
    },
    Local {
        node: NodeIndex,
        incarnation: u64,
        event: L,
        handle: TimerHandle,
    },
    External {
        node: NodeIndex,
        event: L,
    },
}

/// Why a run stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// Reached the requested time.
    Horizon,
    /// Nothing left to deliver.
    Quiet,
    /// The event budget ran out.
    Budget,
    /// The caller's predicate was satisfied.
    Done,
}

/// Message accounting for the whole run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NetStats {
    /// Messages nodes sent (before the network acted on them).
    pub sent: u64,
    /// Sends the network lost (loss or partition).
    pub lost: u64,
    /// Extra copies the network delivered.
    pub duplicated: u64,
    /// Sends dropped because the receiver's lane for the sender was full.
    pub overflowed: u64,
}

/// Lane overflow caused by one sender (D-58).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Overflow {
    pub count: u64,
    /// Virtual time of the most recent overflow.
    pub last: Option<u64>,
}

type Src<N> = Box<dyn Source<N>>;

pub struct Cluster<N: SimNode, Net> {
    slots: Vec<Slot<N>>,
    sched: Scheduler<Envelope<N::Msg, N::Local>>,
    pub network: Net,
    root: Rng,
    net_rng: Rng,
    source: Option<(Src<N>, Rng)>,
    trace: Trace,
    handles: BTreeMap<TimerHandle, Key>,
    next_handle: u64,
    budget: Option<u64>,
    delivered: u64,
    dropped: u64,
    lane_capacity: usize,
    /// In-flight messages per `from * n + to`.
    lanes: Vec<usize>,
    stats: NetStats,
    overflow: Vec<Overflow>,
}

impl<N: SimNode, Net: Network<N::Msg>> Cluster<N, Net> {
    /// Nodes are created down; call [`Cluster::start`] for each. Every node
    /// and the network get independent random streams forked from `seed`.
    pub fn new(nodes: Vec<N>, network: Net, seed: u64) -> Self {
        let mut root = Rng::seeded(seed);
        let net_rng = root.fork();
        let slots: Vec<Slot<N>> = nodes
            .into_iter()
            .map(|node| Slot {
                node,
                up: false,
                incarnation: 0,
                rng: root.fork(),
            })
            .collect();
        let n = slots.len();
        Self {
            slots,
            sched: Scheduler::default(),
            network,
            root,
            net_rng,
            source: None,
            trace: Trace::new(true),
            handles: BTreeMap::new(),
            next_handle: 0,
            budget: None,
            delivered: 0,
            dropped: 0,
            lane_capacity: DEFAULT_LANE_CAPACITY,
            lanes: vec![0; n * n],
            stats: NetStats::default(),
            overflow: vec![Overflow::default(); n],
        }
    }

    /// Stops runs after `events` deliveries in total.
    #[must_use]
    pub fn with_budget(mut self, events: u64) -> Self {
        self.budget = Some(events);
        self
    }

    /// Bounds the messages in flight on each `(sender, receiver)` lane.
    ///
    /// # Panics
    ///
    /// If `capacity` is zero.
    #[must_use]
    pub fn with_lane_capacity(mut self, capacity: usize) -> Self {
        assert!(capacity > 0, "a lane must hold at least one message");
        self.lane_capacity = capacity;
        self
    }

    /// Attaches a source of external events, with its own random stream, and
    /// schedules its first event.
    #[must_use]
    pub fn with_source(mut self, source: impl Source<N> + 'static) -> Self {
        let rng = self.root.fork();
        self.source = Some((Box::new(source), rng));
        self.pull_source();
        self
    }

    pub fn now(&self) -> u64 {
        self.sched.now()
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    pub fn node(&self, i: NodeIndex) -> &N {
        &self.slots[i].node
    }

    pub fn node_mut(&mut self, i: NodeIndex) -> &mut N {
        &mut self.slots[i].node
    }

    pub fn nodes(&self) -> impl Iterator<Item = &N> {
        self.slots.iter().map(|s| &s.node)
    }

    pub fn is_up(&self, i: NodeIndex) -> bool {
        self.slots[i].up
    }

    pub fn trace(&self) -> &Trace {
        &self.trace
    }

    /// Events delivered so far.
    pub fn delivered(&self) -> u64 {
        self.delivered
    }

    /// Events dropped because their node was down or restarted.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    pub fn net_stats(&self) -> NetStats {
        self.stats
    }

    /// Lane overflow caused by sender `i`.
    pub fn overflow(&self, i: NodeIndex) -> Overflow {
        self.overflow[i]
    }

    /// Messages in flight from `from` to `to`.
    pub fn in_flight(&self, from: NodeIndex, to: NodeIndex) -> usize {
        self.lanes[from * self.slots.len() + to]
    }

    /// Boots node `i` (or reboots it after a crash).
    pub fn start(&mut self, i: NodeIndex) {
        let n = self.slots.len();
        let slot = &mut self.slots[i];
        slot.up = true;
        let mut ctx = Ctx::new(self.sched.now(), i, n, &mut self.next_handle, &mut slot.rng);
        slot.node.start(&mut ctx);
        let Ctx {
            actions, record, ..
        } = ctx;
        let label = format!("start (incarnation {})", self.slots[i].incarnation);
        self.trace.extend(
            self.sched.now(),
            i,
            &label,
            &digest_bytes(&actions, &record),
        );
        self.apply(i, actions);
    }

    /// Stops node `i`: volatile state and its pending local events are lost;
    /// messages already in flight to it are dropped if they arrive while it
    /// is down.
    pub fn crash(&mut self, i: NodeIndex) {
        let slot = &mut self.slots[i];
        slot.up = false;
        slot.incarnation += 1;
        slot.node.crash();
        self.sched
            .retain(|e| !matches!(e, Envelope::Local { node, .. } if *node == i));
        self.trace.extend(self.sched.now(), i, "crash", &[]);
    }

    /// Delivers until virtual time `until`, the queue empties, or the budget
    /// runs out.
    pub fn run_until(&mut self, until: u64) -> Stop {
        self.run_while(until, |_| false)
    }

    /// Like [`Cluster::run_until`], but also stops (with [`Stop::Done`]) as
    /// soon as `done` holds after a delivery.
    pub fn run_while(&mut self, until: u64, mut done: impl FnMut(&Self) -> bool) -> Stop {
        loop {
            if self.budget.is_some_and(|b| self.delivered >= b) {
                return Stop::Budget;
            }
            let Some((_, envelope)) = self.sched.pop_until(until) else {
                let quiet = self.sched.is_empty();
                self.sched.advance_to(until);
                return if quiet { Stop::Quiet } else { Stop::Horizon };
            };
            self.deliver(envelope);
            if done(self) {
                return Stop::Done;
            }
        }
    }

    fn pull_source(&mut self) {
        let now = self.sched.now();
        let Some((source, rng)) = self.source.as_mut() else {
            return;
        };
        let view = View { slots: &self.slots };
        if let Some((delay, node, event)) = source.next(now, rng, view) {
            self.sched.push(delay, Envelope::External { node, event });
        }
    }

    fn deliver(&mut self, envelope: Envelope<N::Msg, N::Local>) {
        let n = self.slots.len();
        let (i, event) = match envelope {
            Envelope::Message { to, from, msg } => {
                self.lanes[from * n + to] -= 1;
                (to, NodeEvent::Message { from, msg })
            }
            Envelope::Local {
                node,
                incarnation,
                event,
                handle,
            } => {
                self.handles.remove(&handle);
                if incarnation != self.slots[node].incarnation {
                    self.dropped += 1;
                    return;
                }
                (node, NodeEvent::Local(event))
            }
            Envelope::External { node, event } => {
                self.pull_source();
                (node, NodeEvent::Local(event))
            }
        };
        if !self.slots[i].up {
            self.dropped += 1;
            return;
        }
        self.delivered += 1;
        let label = format!("{event:?}");
        let slot = &mut self.slots[i];
        let mut ctx = Ctx::new(self.sched.now(), i, n, &mut self.next_handle, &mut slot.rng);
        slot.node.handle(&mut ctx, event);
        let Ctx {
            actions, record, ..
        } = ctx;
        self.trace.extend(
            self.sched.now(),
            i,
            &label,
            &digest_bytes(&actions, &record),
        );
        self.apply(i, actions);
    }

    fn apply(&mut self, i: NodeIndex, actions: Vec<Action<N::Msg, N::Local>>) {
        let now = self.sched.now();
        let n = self.slots.len();
        let incarnation = self.slots[i].incarnation;
        for action in actions {
            match action {
                Action::Send { to, msg } => {
                    self.stats.sent += 1;
                    let lane = i * n + to;
                    if self.lanes[lane] >= self.lane_capacity {
                        // D-58: tail drop on the sender's own lane.
                        self.stats.overflowed += 1;
                        self.overflow[i].count += 1;
                        self.overflow[i].last = Some(now);
                        continue;
                    }
                    let delays = self.network.route(now, i, to, &msg, &mut self.net_rng);
                    match delays.len() {
                        0 => self.stats.lost += 1,
                        k => self.stats.duplicated += k as u64 - 1,
                    }
                    for delay in delays {
                        self.lanes[lane] += 1;
                        self.sched.push(
                            delay,
                            Envelope::Message {
                                to,
                                from: i,
                                msg: msg.clone(),
                            },
                        );
                    }
                }
                Action::Local {
                    delay,
                    event,
                    handle,
                } => {
                    let key = self.sched.push(
                        delay,
                        Envelope::Local {
                            node: i,
                            incarnation,
                            event,
                            handle,
                        },
                    );
                    self.handles.insert(handle, key);
                }
                Action::Cancel(handle) => {
                    if let Some(key) = self.handles.remove(&handle) {
                        self.sched.cancel(key);
                    }
                }
            }
        }
    }
}

fn digest_bytes<M: std::fmt::Debug, L: std::fmt::Debug>(
    actions: &[Action<M, L>],
    record: &[u8],
) -> Vec<u8> {
    let mut bytes = format!("{actions:?}").into_bytes();
    bytes.extend_from_slice(record);
    bytes
}
