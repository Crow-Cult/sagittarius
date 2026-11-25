//! The M3 scenario matrix (E3.5), as fixtures. Each covers one line of the
//! verification strategy's required scenarios; together they span 4 equal
//! validators with one faulty, 7 with two faulty, and unequal stake within
//! the fault bound. One more entry runs beyond the bound as an experiment:
//! it is reported, not asserted.
//!
//! All scenarios use short timers (Δ = 20 ms, base 100 ms, cap 2 s) so a
//! run takes seconds of virtual time, with GST at the end of the last
//! phase and the D-50 liveness bound checked after it.

use sagittarius_testkit::TestNetwork;

use crate::fixture::Fixture;

/// `Δ, base, cap` for every catalog scenario.
pub const TIMING: &str = "20,100,2000";

/// Canonical index of the first validator with `power`.
fn node_with_power(powers: &[u64], power: u64) -> usize {
    let net = TestNetwork::new(powers);
    (0..net.len())
        .find(|&i| net.power(i) == power)
        .expect("power in the set")
}

fn scenario(name: &str, seed: u64, validators: &[u64], height: u64) -> Fixture {
    let mut f = Fixture::new("network", seed);
    f.set("name", name);
    f.set(
        "validators",
        validators
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(","),
    );
    f.set("timing", TIMING);
    f.set("delta", 15);
    f.set("height", height);
    f.set("limit_ms", 120_000);
    f.set("expect", "pass");
    f.set("clients", 6);
    f.set("submit_ms", "5..20");
    for share in ["stale", "gapped", "invalid", "malformed", "duplicate"] {
        f.set(share, 30);
    }
    f
}

fn with(mut f: Fixture, entries: &[(&str, &str)]) -> Fixture {
    for (k, v) in entries {
        f.set(k, v);
    }
    f
}

/// Every M3 scenario, in report order. One table, kept in one place.
#[allow(clippy::too_many_lines)]
pub fn catalog() -> Vec<Fixture> {
    let four = [1, 1, 1, 1];
    let five = [1, 1, 1, 1, 1];
    let seven = [1, 1, 1, 1, 1, 1, 1];
    let unequal = [1, 2, 3, 4];
    let lagging = [1, 10, 10, 10];
    let low = node_with_power(&lagging, 1);
    let byz = (low + 1) % lagging.len();
    let three = node_with_power(&unequal, 3);
    vec![
        scenario("healthy", 1, &four, 40),
        scenario("healthy-seven", 2, &seven, 30),
        with(
            scenario("unequal-stake", 3, &unequal, 30),
            &[(&format!("byzantine.{three}"), "silent")],
        ),
        with(
            scenario("faulty-leader", 4, &four, 30),
            &[("byzantine.0", "silent")],
        ),
        with(
            scenario("seven-two-faulty", 5, &seven, 30),
            &[
                ("byzantine.0", "silent"),
                ("twins", "1"),
                ("byzantine.7", "impersonate replay=200"),
            ],
        ),
        with(
            scenario("delayed-qc", 6, &four, 30),
            &[("byzantine.2", "delay=newviews,proposals:300")],
        ),
        with(
            scenario("isolated-minority", 7, &four, 30),
            &[("phase.0", "0..3000 partition=3")],
        ),
        with(
            scenario("no-quorum-split", 8, &four, 30),
            &[("phase.0", "0..2000 partition=0,1|2,3")],
        ),
        with(
            scenario("partition-healing", 9, &four, 30),
            &[
                ("phase.0", "0..1000 partition=0"),
                ("phase.1", "1000..2000 partition=0,1|2,3"),
                ("phase.2", "2000..3000 partition=3"),
            ],
        ),
        with(
            scenario("repeated-view-changes", 10, &four, 30),
            &[("phase.0", "0..3000 loss=400 delay=1..60")],
        ),
        with(
            scenario("lagging-recovery", 11, &lagging, 250),
            &[("crash.0", &format!("{low}@300..8000"))],
        ),
        with(
            scenario("crash-boundaries", 12, &four, 60),
            &[
                ("crash.0", "0@500..900"),
                ("crash.1", "1@1500..1700"),
                ("crash.2", "2@2500..2510"),
                ("crash.3", "3@3500..3501"),
            ],
        ),
        with(
            scenario("competing-forks", 13, &four, 30),
            &[
                ("twins", "0"),
                ("phase.0", "1000..1700 partition=0,1,2|4,3"),
                ("phase.1", "1700..2400 partition=4,1,2|0,3"),
                ("phase.2", "2400..3100 partition=0,2,3|4,1"),
                ("phase.3", "3100..3800 partition=4,2,3|0,1"),
            ],
        ),
        with(
            scenario("duplicate-traffic", 14, &four, 30),
            &[
                ("phase.0", "0..3000 dup=500 delay=1..60"),
                ("byzantine.1", "replay=300"),
            ],
        ),
        with(
            scenario("payload-withholding", 15, &four, 30),
            &[("byzantine.3", "split=0 withhold=votes")],
        ),
        with(
            scenario("lock-split", 19, &four, 40),
            &[("byzantine.3", "split=0 withhold=votes,newviews,timeouts")],
        ),
        with(
            scenario("resource-flood", 16, &four, 30),
            &[("byzantine.2", "flood=200"), ("lanes", "64")],
        ),
        with(
            scenario("twins-livelessness", 17, &four, 30),
            &[
                ("twins", "0"),
                ("byzantine.0", "split=1 withhold=votes,newviews,timeouts"),
                ("byzantine.4", "split=2 withhold=votes,newviews,timeouts"),
                ("phase.0", "0..2000 delay=1..60"),
            ],
        ),
        // D-101, D-104: a validator down from the start loses its views to
        // replacements once the activity window passes; the catalog test
        // asserts at least half the healthy finality rate.
        with(
            scenario("crashed-validator", 20, &four, 200),
            &[("byzantine.0", "silent")],
        ),
        // D-103: an honest low-stake validator whose messages always arrive
        // last is never needed for a quorum and rarely leads, yet leaders
        // wait for it at the edge of the activity window, so it keeps its
        // D-13 views.
        with(
            scenario("slow-validator", 21, &lagging, 400),
            &[
                (&format!("slow.{low}"), "12"),
                (&format!("min_led.{low}"), "75"),
            ],
        ),
        // D-103: a Byzantine validator also drops that vote from the QCs it
        // proposes on; honest leaders' QCs keep the slow validator active.
        with(
            scenario("dropped-votes", 22, &lagging, 400),
            &[
                (&format!("byzantine.{byz}"), &format!("omit={low}")),
                (&format!("slow.{low}"), "12"),
                (&format!("min_led.{low}"), "75"),
            ],
        ),
        // D-126: the exchange under the same faults; every node's book must
        // match and keep the engine invariants after every block. D-127:
        // nodes certify their roots; certificates must agree with each
        // other and with every node's own root.
        with(
            scenario("exchange-healthy", 23, &four, 40),
            &[("app", "exchange")],
        ),
        with(
            scenario("exchange-crashes", 24, &four, 60),
            &[
                ("app", "exchange"),
                ("crash.0", "0@500..900"),
                ("crash.1", "1@1500..1700"),
                ("crash.2", "2@2500..2510"),
                ("crash.3", "3@3500..3501"),
            ],
        ),
        with(
            scenario("exchange-lagging", 25, &lagging, 250),
            &[
                ("app", "exchange"),
                ("crash.0", &format!("{low}@300..8000")),
            ],
        ),
        with(
            scenario("exchange-byzantine-leader", 26, &four, 30),
            &[
                ("app", "exchange"),
                ("byzantine.3", "split=0 withhold=votes"),
            ],
        ),
        // D-138: protocol version 2 with skewed clocks. Node 0's clock runs
        // 5 s ahead, so every other node refuses its blocks and its views
        // fail as a faulty leader's would; nodes 1 and 2 are 700 ms apart,
        // so 1 refuses 2's blocks but the other three certify them.
        with(
            scenario("clock-skew", 27, &four, 40),
            &[
                ("version", "2"),
                ("skew.0", "5000"),
                ("skew.1", "-400"),
                ("skew.2", "300"),
            ],
        ),
        // E6.4: version 2 chains across the first epoch boundary (height
        // 1,000): the handoff to the next epoch's reducer at view 0 (D-165,
        // D-166), a set change with new powers taking over there (D-161),
        // and crashes on both sides of the boundary (D-167).
        with(
            scenario("epoch-handoff", 28, &four, 1_100),
            &[("version", "2")],
        ),
        with(
            scenario("epoch-set-change", 29, &four, 1_100),
            &[("version", "2"), ("set_change.0", "1,2,3,4")],
        ),
        with(
            scenario("epoch-crashes", 30, &four, 1_100),
            &[
                ("version", "2"),
                ("crash.0", "0@25040..25290"),
                ("crash.1", "1@25047..25049"),
                ("crash.2", "2@25350..26500"),
                ("crash.3", "3@25150..25152"),
            ],
        ),
        // E6.5: membership changes at the boundary. Keys outside the
        // genesis set run D-172 followers until a set holds them; removed
        // validators follow from then on (D-153).
        with(
            scenario("epoch-add", 31, &four, 1_100),
            &[
                ("version", "2"),
                ("followers", "1"),
                ("set_change.0", "1,1,1,1,1"),
            ],
        ),
        // The removed validator is cut off from 27.5 s to 29 s, across the
        // boundary (near 27.8 s): it misses the closing commit and hears
        // nothing of epoch 1, until a member answers its epoch 0 messages
        // (D-172).
        with(
            scenario("epoch-remove", 32, &five, 1_100),
            &[
                ("version", "2"),
                ("set_change.0", "1,1,1,1,0"),
                ("phase.0", "27500..29000 partition=0,1,2,3|4"),
            ],
        ),
        // The holder of validator 3's key replays its old messages; the
        // change moves its seat to a fresh key.
        with(
            scenario("epoch-replace-key", 33, &four, 1_100),
            &[
                ("version", "2"),
                ("followers", "1"),
                ("set_change.0", "1,1,1,0,1"),
                ("byzantine.3", "replay=300"),
            ],
        ),
        // Validator 3 is cut off from 25 s to 27.5 s, across the boundary
        // (near 26.4 s with the split), and the joining node is down from
        // 26 s to 27 s: epoch 0 closes with three of four, and epoch 1 has
        // no quorum (three of five) until the joiner is back.
        with(
            scenario("epoch-partition", 34, &four, 1_100),
            &[
                ("version", "2"),
                ("followers", "1"),
                ("set_change.0", "1,1,1,1,1"),
                ("phase.0", "25000..27500 partition=0,1,2,4|3"),
                ("crash.0", "4@26000..27000"),
            ],
        ),
        // The outgoing validator is twinned and shows its proposals to
        // different nodes in the last views of its epoch.
        with(
            scenario("epoch-byzantine-outgoing", 35, &five, 1_100),
            &[
                ("version", "2"),
                ("set_change.0", "1,1,1,1,0"),
                ("twins", "4"),
                ("byzantine.4", "split=0 withhold=votes,newviews,timeouts"),
                ("byzantine.5", "split=1 withhold=votes,newviews,timeouts"),
            ],
        ),
        // E8.7 (D-203, D-207): the exchange's default, protocol version 3,
        // certifies both commitments. The scenarios that stress
        // certificates again on it: an epoch boundary, a set change there,
        // crashes on both sides of it, and a Byzantine leader. Every honest
        // node must certify commitment 2 too, for the same blocks.
        with(
            scenario("tree-epoch-handoff", 36, &four, 1_100),
            &[("app", "exchange"), ("version", "3")],
        ),
        with(
            scenario("tree-set-change", 37, &four, 1_100),
            &[
                ("app", "exchange"),
                ("version", "3"),
                ("set_change.0", "1,2,3,4"),
            ],
        ),
        with(
            scenario("tree-epoch-crashes", 38, &four, 1_100),
            &[
                ("app", "exchange"),
                ("version", "3"),
                ("crash.0", "0@25040..25290"),
                ("crash.1", "1@25047..25049"),
                ("crash.2", "2@25350..26500"),
                ("crash.3", "3@25150..25152"),
            ],
        ),
        with(
            scenario("tree-byzantine-leader", 39, &four, 60),
            &[
                ("app", "exchange"),
                ("version", "3"),
                ("byzantine.3", "split=0 withhold=votes"),
            ],
        ),
        with(
            scenario("beyond-the-bound", 18, &four, 30),
            &[
                ("expect", "experiment"),
                ("liveness", "off"),
                ("twins", "0,1"),
                ("phase.0", "0..1500 partition=0,1,2|4,5,3"),
                ("phase.1", "1500..3000 partition=4,1,2|0,5,3"),
            ],
        ),
    ]
}

/// The catalog scenario called `name`.
pub fn find(name: &str) -> Option<Fixture> {
    catalog().into_iter().find(|f| f.get("name") == Some(name))
}

/// One line on what a catalog scenario exercises, for reports.
pub fn about(name: &str) -> &'static str {
    match name {
        "healthy" => "Four equal validators, no faults.",
        "healthy-seven" => "Seven equal validators, no faults.",
        "unequal-stake" => "Stakes 1, 2, 3, 4; the power-3 validator is silent (3B < W).",
        "faulty-leader" => "One silent validator of four: its views time out.",
        "seven-two-faulty" => {
            "Seven validators, two Byzantine: one silent, one twinned, forging and replaying."
        }
        "delayed-qc" => "A Byzantine node holds QC-carrying messages back 15Δ (late QC reveal).",
        "isolated-minority" => "One node cut off for 3 s, then GST.",
        "no-quorum-split" => "A 2 | 2 split for 2 s: no quorum anywhere, then GST.",
        "partition-healing" => "Three successive partitions, then GST.",
        "repeated-view-changes" => "40% loss for 3 s: views keep timing out, then GST.",
        "lagging-recovery" => {
            "The low-stake node is down 7.7 s, falls over 128 blocks behind, and catches up by range sync."
        }
        "crash-boundaries" => "Every node crashes once, for 400 ms down to 1 ms.",
        "crashed-validator" => {
            "One silent validator of four from the start: replaced as leader after the activity window."
        }
        "slow-validator" => {
            "Stakes 1, 10, 10, 10; the power-1 validator is 12 ms slower than the rest yet keeps its D-13 views (at-risk wait)."
        }
        "dropped-votes" => {
            "As slow-validator, and a Byzantine validator drops the slow one's vote from its QCs; it still keeps its views."
        }
        "competing-forks" => {
            "A twinned validator moved between partitions builds competing branches."
        }
        "duplicate-traffic" => {
            "Half of all messages duplicated, and one node replays old messages."
        }
        "payload-withholding" => {
            "A Byzantine leader shows proposals to one node and withholds votes."
        }
        "lock-split" => {
            "Two-phase livelessness: a Byzantine leader shows its QC to one node only (needs D-69)."
        }
        "twins-livelessness" => "The same attack with Twins showing proposals to different nodes.",
        "resource-flood" => "One node sends everything 200 times into 64-message lanes.",
        "clock-skew" => {
            "Protocol version 2 (block timestamps); one clock 5 s ahead, two others 700 ms apart: far-ahead blocks get no votes."
        }
        "exchange-healthy" => {
            "The devnet exchange on four equal validators: clients trade, cancel, transfer and mint; roots certified every ten heights."
        }
        "exchange-crashes" => {
            "The exchange while every node crashes once and resumes from its journal and block store."
        }
        "exchange-lagging" => {
            "The exchange's low-stake node falls over 128 blocks behind and catches up by range sync."
        }
        "exchange-byzantine-leader" => {
            "The exchange with a Byzantine leader that shows proposals to one node and withholds votes."
        }
        "epoch-handoff" => {
            "Protocol version 2 across the first epoch boundary (height 1,000): each node closes epoch 0 and starts epoch 1 at view 0."
        }
        "epoch-set-change" => {
            "A set change signed by all four validators in epoch 0 sets the powers to 1, 2, 3, 4, and epoch 1 runs with them."
        }
        "epoch-crashes" => {
            "Four nodes crash around the epoch boundary and resume from their journals in the epoch their store is in; a failed view after height 1,000 makes the closing commit bridge a suffix block."
        }
        "epoch-add" => {
            "A fifth key follows epoch 0 by committed ranges; a set change adds it and it proposes and votes in epoch 1."
        }
        "epoch-remove" => {
            "Five validators; a set change removes the fifth, which is cut off across the boundary, is woken by an epoch 0 answer, and follows epoch 1 without signing."
        }
        "epoch-replace-key" => {
            "Validator 3's key is compromised and replays old messages; a set change moves its seat to a fresh key."
        }
        "epoch-partition" => {
            "A key joins while validator 3 is cut off across the boundary and the joining node crashes there: epoch 1 waits for it, and 3 catches up into epoch 1."
        }
        "epoch-byzantine-outgoing" => {
            "The validator a set change removes is twinned and equivocates until the boundary; epoch 1 runs without it."
        }
        "tree-epoch-handoff" => {
            "The exchange on protocol version 3 (D-207's default) across the first epoch boundary: both commitments certified on every honest node, for the same blocks."
        }
        "tree-set-change" => {
            "As epoch-set-change, on the exchange at version 3: the new powers take over at the boundary, and commitment 2 is certified on both sides of it."
        }
        "tree-epoch-crashes" => {
            "As epoch-crashes, on the exchange at version 3: nodes rebuild their trees from journals and stores and certify commitment 2 again."
        }
        "tree-byzantine-leader" => {
            "The exchange at version 3 with a Byzantine leader that shows proposals to one node and withholds votes: tree certificates still form."
        }
        "beyond-the-bound" => {
            "Experiment: two Byzantine validators of four (3B >= W). Expected to fork."
        }
        _ => "",
    }
}
