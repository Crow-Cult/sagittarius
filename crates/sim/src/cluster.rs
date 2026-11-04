//! N nodes on one virtual clock: delivery, node-local events, crashes, an
//! event budget, and the trace digest chain.

use std::collections::BTreeMap;

use crate::network::Network;
use crate::node::{Action, Ctx, NodeEvent, NodeIndex, SimNode, TimerHandle};
use crate::rng::Rng;
use crate::scheduler::{Key, Scheduler};
use crate::trace::Trace;

/// A node and its lifecycle.
pub struct Slot<N> {
    pub node: N,
    pub up: bool,
    incarnation: u64,
    rng: Rng,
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

pub struct Cluster<N: SimNode, Net> {
    slots: Vec<Slot<N>>,
    sched: Scheduler<Envelope<N::Msg, N::Local>>,
    pub network: Net,
    net_rng: Rng,
    trace: Trace,
    handles: BTreeMap<TimerHandle, Key>,
    next_handle: u64,
    budget: Option<u64>,
    delivered: u64,
    dropped: u64,
}

impl<N: SimNode, Net: Network<N::Msg>> Cluster<N, Net> {
    /// Nodes are created down; call [`Cluster::start`] for each. Every node
    /// and the network get independent random streams forked from `seed`.
    pub fn new(nodes: Vec<N>, network: Net, seed: u64) -> Self {
        let mut root = Rng::seeded(seed);
        let net_rng = root.fork();
        let slots = nodes
            .into_iter()
            .map(|node| Slot {
                node,
                up: false,
                incarnation: 0,
                rng: root.fork(),
            })
            .collect();
        Self {
            slots,
            sched: Scheduler::default(),
            network,
            net_rng,
            trace: Trace::new(true),
            handles: BTreeMap::new(),
            next_handle: 0,
            budget: None,
            delivered: 0,
            dropped: 0,
        }
    }

    /// Stops runs after `events` deliveries in total.
    #[must_use]
    pub fn with_budget(mut self, events: u64) -> Self {
        self.budget = Some(events);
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

    fn deliver(&mut self, envelope: Envelope<N::Msg, N::Local>) {
        let (i, event) = match envelope {
            Envelope::Message { to, from, msg } => (to, NodeEvent::Message { from, msg }),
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
        };
        if !self.slots[i].up {
            self.dropped += 1;
            return;
        }
        self.delivered += 1;
        let label = format!("{event:?}");
        let n = self.slots.len();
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
        let incarnation = self.slots[i].incarnation;
        for action in actions {
            match action {
                Action::Send { to, msg } => {
                    let delays = self.network.route(now, i, to, &msg, &mut self.net_rng);
                    for delay in delays {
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
