//! E3.1 generic core with a toy node: event order, cancellation, crashes,
//! the event budget, determinism, and divergence reports.

use sagittarius_sim::{
    Cluster, Ctx, FixedDelay, Network, NodeEvent, NodeIndex, Rng, SimNode, Source, Stop, Timeline,
    TimerHandle, View,
};

/// Gossips a counter: on each message it records the value, and every
/// `period` ms it sends `value + 1` to a random peer. A local "cancel" timer
/// is armed and cancelled to exercise handles.
#[derive(Default)]
struct Ping {
    period: u64,
    seen: Vec<(u64, NodeIndex, u64)>,
    ticks: u64,
    volatile: u64,
    durable: u64,
    starts: u64,
    stray: Option<TimerHandle>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tick {
    Send,
    Stray,
}

impl SimNode for Ping {
    type Msg = u64;
    type Local = Tick;

    fn handle(&mut self, ctx: &mut Ctx<'_, u64, Tick>, event: NodeEvent<u64, Tick>) {
        match event {
            NodeEvent::Message { from, msg } => {
                self.seen.push((ctx.now(), from, msg));
                self.durable = self.durable.max(msg);
            }
            NodeEvent::Local(Tick::Send) => {
                self.ticks += 1;
                self.volatile += 1;
                let n = ctx.nodes() as u64;
                let me = ctx.me();
                let mut to = usize::try_from(ctx.rng().below(n)).unwrap();
                if to == me {
                    to = (to + 1) % ctx.nodes();
                }
                ctx.send(to, self.durable + 1);
                ctx.schedule(self.period, Tick::Send);
            }
            NodeEvent::Local(Tick::Stray) => panic!("a cancelled timer fired"),
        }
    }

    fn crash(&mut self) {
        self.volatile = 0;
    }

    fn start(&mut self, ctx: &mut Ctx<'_, u64, Tick>) {
        self.starts += 1;
        ctx.schedule(self.period, Tick::Send);
        let stray = ctx.schedule(1, Tick::Stray);
        ctx.cancel(stray);
        self.stray = Some(stray);
    }
}

fn cluster<Net: Network<u64>>(network: Net, seed: u64) -> Cluster<Ping, Net> {
    let nodes = (0..4)
        .map(|i| Ping {
            period: 7 + i,
            ..Ping::default()
        })
        .collect();
    let mut c = Cluster::new(nodes, network, seed);
    for i in 0..c.len() {
        c.start(i);
    }
    c
}

#[test]
fn messages_arrive_in_time_order_and_cancelled_timers_never_fire() {
    let mut c = cluster(FixedDelay(5), 1);
    assert_eq!(c.run_until(500), Stop::Horizon);
    assert_eq!(c.now(), 500);
    for node in c.nodes() {
        assert!(node.seen.windows(2).all(|w| w[0].0 <= w[1].0));
        // Periods are 7 to 10 ms: at least 50 ticks in 500 ms.
        assert!(node.ticks >= 50, "{}", node.ticks);
    }
    let total: usize = c.nodes().map(|n| n.seen.len()).sum();
    let ticks: u64 = c.nodes().map(|n| n.ticks).sum();
    // Every send arrives 5 ms later; the last few may still be in flight.
    assert!(ticks - total as u64 <= 4, "{ticks} sent, {total} received");
}

#[test]
fn the_same_seed_replays_the_same_trace_and_another_seed_diverges() {
    let run = |seed| {
        let mut c = cluster(FixedDelay(3), seed);
        c.run_until(300);
        c
    };
    let (a, b, other) = (run(9), run(9), run(10));
    assert!(a.trace().len() > 100);
    assert_eq!(a.trace().head(), b.trace().head());
    assert_eq!(a.trace().first_divergence(b.trace()), None);
    let divergence = a
        .trace()
        .first_divergence(other.trace())
        .expect("seeds differ");
    // The four starts draw no randomness; the first tick picks a random
    // destination, and that is where the runs part.
    assert_eq!(divergence.index, 4, "{divergence}");
    assert!(divergence.left.unwrap().label.contains("Send"));
}

#[test]
fn a_crash_drops_volatile_state_and_pending_local_events() {
    let mut c = cluster(FixedDelay(4), 3);
    c.run_until(100);
    let ticks_before = c.node(2).ticks;
    c.crash(2);
    assert!(!c.is_up(2));
    assert_eq!(c.node(2).volatile, 0);
    let durable = c.node(2).durable;
    c.run_until(200);
    assert_eq!(c.node(2).ticks, ticks_before, "no timer survives the crash");
    assert!(c.dropped() > 0, "messages to the down node are dropped");
    assert_eq!(c.node(2).durable, durable);
    c.start(2);
    c.run_until(300);
    assert!(c.node(2).ticks > ticks_before);
    assert_eq!(c.node(2).starts, 2);
}

#[test]
fn the_event_budget_stops_a_run() {
    let mut c = cluster(FixedDelay(2), 5).with_budget(57);
    assert_eq!(c.run_until(u64::MAX), Stop::Budget);
    assert_eq!(c.delivered(), 57);
    let mut d = cluster(FixedDelay(2), 5);
    assert_eq!(d.run_while(1_000, |c| c.delivered() == 30), Stop::Done);
    assert_eq!(d.delivered(), 30);
}

#[test]
fn networks_that_lose_or_duplicate_are_honored() {
    struct Lossy;
    impl Network<u64> for Lossy {
        fn route(
            &mut self,
            _: u64,
            from: NodeIndex,
            _: NodeIndex,
            _: &u64,
            rng: &mut Rng,
        ) -> Vec<u64> {
            match (from, rng.below(3)) {
                (0, _) => Vec::new(),
                (_, 0) => vec![1, 2],
                _ => vec![1],
            }
        }
    }
    let mut c = cluster(Lossy, 8);
    c.run_until(400);
    for node in c.nodes() {
        assert!(
            node.seen.iter().all(|(_, from, _)| *from != 0),
            "node 0 is muted"
        );
    }
    let received: usize = c.nodes().map(|n| n.seen.len()).sum();
    let sent: u64 = c.nodes().skip(1).map(|n| n.ticks).sum();
    assert!(received as u64 > sent, "duplicates arrive");
}

/// Sends numbered messages on command; records what arrives.
#[derive(Default)]
struct Burst {
    received: Vec<(u64, NodeIndex, u64)>,
    next: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cmd {
    /// Send `count` numbered messages to `to`, `every` ms apart (0 = at once).
    Send {
        to: NodeIndex,
        count: u64,
        every: u64,
    },
}

impl SimNode for Burst {
    type Msg = u64;
    type Local = Cmd;

    fn handle(&mut self, ctx: &mut Ctx<'_, u64, Cmd>, event: NodeEvent<u64, Cmd>) {
        match event {
            NodeEvent::Message { from, msg } => self.received.push((ctx.now(), from, msg)),
            NodeEvent::Local(Cmd::Send { to, count, every }) => {
                if every == 0 {
                    for _ in 0..count {
                        ctx.send(to, self.next);
                        self.next += 1;
                    }
                } else if count > 0 {
                    ctx.send(to, self.next);
                    self.next += 1;
                    ctx.schedule(
                        every,
                        Cmd::Send {
                            to,
                            count: count - 1,
                            every,
                        },
                    );
                }
            }
        }
    }

    fn crash(&mut self) {}

    fn start(&mut self, _: &mut Ctx<'_, u64, Cmd>) {}
}

/// A scripted source: fixed `(delay, node, command)` steps.
struct Script(std::vec::IntoIter<(u64, NodeIndex, Cmd)>);

impl Source<Burst> for Script {
    fn next(&mut self, _: u64, _: &mut Rng, _: View<'_, Burst>) -> Option<(u64, NodeIndex, Cmd)> {
        self.0.next()
    }
}

fn bursts<Net: Network<u64>>(
    n: usize,
    network: Net,
    steps: Vec<(u64, NodeIndex, Cmd)>,
) -> Cluster<Burst, Net> {
    let nodes = (0..n).map(|_| Burst::default()).collect();
    let mut c = Cluster::new(nodes, network, 11).with_source(Script(steps.into_iter()));
    for i in 0..n {
        c.start(i);
    }
    c
}

#[test]
fn a_flood_fills_only_the_flooders_lane() {
    let steps = vec![
        (
            0,
            0,
            Cmd::Send {
                to: 2,
                count: 10_000,
                every: 0,
            },
        ),
        (
            0,
            1,
            Cmd::Send {
                to: 2,
                count: 50,
                every: 2,
            },
        ),
    ];
    let mut c = bursts(3, FixedDelay(20), steps).with_lane_capacity(16);
    c.run_until(1_000);
    let from = |sender| c.node(2).received.iter().filter(|r| r.1 == sender).count();
    assert_eq!(from(0), 16, "the flooder's lane holds 16");
    // At one message per 2 ms with 20 ms delay, the honest lane holds at most 10.
    assert_eq!(from(1), 50, "honest traffic is untouched");
    assert_eq!(c.overflow(0).count, 10_000 - 16);
    assert_eq!(c.overflow(0).last, Some(0));
    assert_eq!(c.overflow(1).count, 0);
    assert_eq!(c.net_stats().overflowed, 10_000 - 16);
    assert_eq!(c.in_flight(0, 2), 0);
}

#[test]
fn external_events_reach_only_running_nodes() {
    let steps = vec![
        (
            5,
            0,
            Cmd::Send {
                to: 1,
                count: 1,
                every: 0,
            },
        ),
        (
            5,
            2,
            Cmd::Send {
                to: 1,
                count: 1,
                every: 0,
            },
        ),
        (
            5,
            0,
            Cmd::Send {
                to: 1,
                count: 1,
                every: 0,
            },
        ),
    ];
    let mut c = bursts(3, FixedDelay(1), steps);
    c.crash(2);
    assert_eq!(c.run_until(100), Stop::Quiet);
    // Steps run 5 ms apart (each delay counts from the previous step).
    let times: Vec<u64> = c.node(1).received.iter().map(|r| r.0).collect();
    assert_eq!(times, [6, 16]);
    assert_eq!(c.dropped(), 1, "the command for the down node is dropped");
}

#[test]
fn a_partition_blocks_traffic_until_it_heals_and_then_delta_holds() {
    let timeline = Timeline::synchronous(8)
        .then("0..300 partition=0|1,2".parse().unwrap())
        .then("300..500 loss=500 dup=300 delay=1..200".parse().unwrap());
    assert_eq!(timeline.gst(), Some(500));
    let steps = vec![
        (
            0,
            0,
            Cmd::Send {
                to: 1,
                count: 100,
                every: 10,
            },
        ),
        (
            0,
            2,
            Cmd::Send {
                to: 1,
                count: 100,
                every: 10,
            },
        ),
    ];
    let mut c = bursts(3, timeline, steps);
    c.run_until(2_000);
    let got = &c.node(1).received;
    // Nothing from the isolated node while it is cut off.
    assert!(
        got.iter()
            .all(|&(t, from, seq)| from != 0 || seq >= 30 || t >= 300)
    );
    assert!(!got.iter().any(|&(_, from, seq)| from == 0 && seq < 30));
    // The other side talks throughout.
    assert!(got.iter().filter(|r| r.1 == 2 && r.0 < 300).count() >= 29);
    // Before GST: losses, duplicates, and reordering all happen.
    let stats = c.net_stats();
    assert!(stats.lost > 30 && stats.duplicated > 0, "{stats:?}");
    let from2: Vec<u64> = got.iter().filter(|r| r.1 == 2).map(|r| r.2).collect();
    assert!(from2.windows(2).any(|w| w[0] > w[1]), "reordered");
    // After GST every message sent arrives once, within delta.
    let late: Vec<_> = got.iter().filter(|r| r.2 >= 50).collect();
    assert_eq!(late.iter().filter(|r| r.1 == 0).count(), 50);
    assert_eq!(late.iter().filter(|r| r.1 == 2).count(), 50);
    for &&(t, _, seq) in &late {
        let sent = seq * 10;
        assert!(
            t > sent && t <= sent + 8,
            "seq {seq} sent {sent} arrived {t}"
        );
    }
}
