//! What the simulator needs from a node (D-48): a step function over
//! delivered messages and node-local events, and crash/start hooks. The node
//! talks back only through [`Ctx`], which the cluster turns into scheduled
//! events.

use std::fmt;

use crate::rng::Rng;

pub type NodeIndex = usize;

/// An event delivered to a node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NodeEvent<M, L> {
    /// A message from another node, through the network.
    Message { from: NodeIndex, msg: M },
    /// Something the node scheduled for itself (a timer, a runtime step).
    Local(L),
}

/// Cancels a scheduled local event.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TimerHandle(pub(crate) u64);

#[derive(Debug)]
pub(crate) enum Action<M, L> {
    Send {
        to: NodeIndex,
        msg: M,
    },
    Local {
        delay: u64,
        event: L,
        handle: TimerHandle,
    },
    Cancel(TimerHandle),
}

/// A node's view of the world while it handles one event.
pub struct Ctx<'a, M, L> {
    now: u64,
    me: NodeIndex,
    nodes: usize,
    pub(crate) actions: Vec<Action<M, L>>,
    next_handle: &'a mut u64,
    rng: &'a mut Rng,
    pub(crate) record: Vec<u8>,
}

impl<'a, M, L> Ctx<'a, M, L> {
    pub(crate) fn new(
        now: u64,
        me: NodeIndex,
        nodes: usize,
        next_handle: &'a mut u64,
        rng: &'a mut Rng,
    ) -> Self {
        Self {
            now,
            me,
            nodes,
            actions: Vec::new(),
            next_handle,
            rng,
            record: Vec::new(),
        }
    }

    pub fn now(&self) -> u64 {
        self.now
    }

    pub fn me(&self) -> NodeIndex {
        self.me
    }

    pub fn nodes(&self) -> usize {
        self.nodes
    }

    pub fn send(&mut self, to: NodeIndex, msg: M) {
        self.actions.push(Action::Send { to, msg });
    }

    /// To every other node.
    pub fn broadcast(&mut self, msg: M)
    where
        M: Clone,
    {
        let (me, nodes) = (self.me, self.nodes);
        for to in (0..nodes).filter(|&j| j != me) {
            self.send(to, msg.clone());
        }
    }

    /// Delivers `event` back to this node after `delay` ms, unless cancelled
    /// or the node crashes first.
    pub fn schedule(&mut self, delay: u64, event: L) -> TimerHandle {
        let handle = TimerHandle(*self.next_handle);
        *self.next_handle += 1;
        self.actions.push(Action::Local {
            delay,
            event,
            handle,
        });
        handle
    }

    pub fn cancel(&mut self, handle: TimerHandle) {
        self.actions.push(Action::Cancel(handle));
    }

    /// This node's own random stream (forked from the scenario seed).
    pub fn rng(&mut self) -> &mut Rng {
        self.rng
    }

    /// Adds `value` to this step's trace digest, beyond the actions the
    /// cluster records anyway (for example, statements the node signed).
    pub fn record(&mut self, value: &impl fmt::Debug) {
        self.record
            .extend_from_slice(format!("{value:?}").as_bytes());
    }
}

/// A simulated node: the protocol under test plus whatever runtime it needs
/// (journal, signer, executor), all deterministic.
pub trait SimNode {
    type Msg: Clone + fmt::Debug;
    type Local: fmt::Debug;

    fn handle(
        &mut self,
        ctx: &mut Ctx<'_, Self::Msg, Self::Local>,
        event: NodeEvent<Self::Msg, Self::Local>,
    );

    /// Loses all volatile state; durable state (journal, ledger) survives.
    fn crash(&mut self);

    /// Boots (or reboots) from durable state.
    fn start(&mut self, ctx: &mut Ctx<'_, Self::Msg, Self::Local>);
}
