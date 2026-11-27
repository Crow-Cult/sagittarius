---
id: D-223
title: E9.5 closes M9; the simulator checks every honest node's detector against the ground truth; amnesia forks are modelled, leave a third provably culpable and are recorded for later; split proposals are harmless alone; a fault-injection build equivocates on the devnet in CI
status: accepted
date: 2026-11-27
deciders: [maintainer]
area: simulator
kind: code
refines: [D-48, D-93, D-218, D-219, D-221]
supersedes: []
superseded_by: []
enforced_by:
  - sim/tests/catalog::the_scenario_matrix_passes_and_renders_the_report
  - sim/tests/byzantine::twins_equivocate_and_honest_nodes_stay_safe_and_live
  - sim::scenarios::accountability::tests::a_member_s_own_conflicting_pair_is_caught_and_catchable
  - sim::scenarios::accountability::tests::a_pair_relayed_by_another_is_not_the_relay_s_to_report
  - sim::scenarios::accountability::tests::a_forged_first_statement_does_not_hide_the_genuine_pair
  - sim::scenarios::accountability::tests::a_crash_forgets_the_first_half
  - orderbook/tests/accountability::a_third_of_the_power_caught_together_loses_everything
  - node/tests/accountability::an_equivocating_validator_is_caught_slashed_and_removed_at_the_boundary
  - spec/tla/amnesia_fork.cfg
  - spec/tla/amnesia_accountable.cfg
  - spec/tla/amnesia_safe.cfg
  - scripts/devnet.py
---

# D-223: E9.5 closes M9; the simulator checks every honest node's detector against the ground truth; amnesia forks are modelled, leave a third provably culpable and are recorded for later; split proposals are harmless alone; a fault-injection build equivocates on the devnet in CI

## Context and problem

E9.3 and E9.4 (D-221, D-222) catch, slash and remove equivocating validators
and manage stake. M9's exit gate asks that an equivocating validator be
caught in the simulator and on the devnet, slashed by rule and removed, and
that no honest validator ever be slashed. Four questions were open:

- **The simulator.** Its Twins already sign conflicting statements, and its
  checks already flag an honest node that signs two. Nothing in it ran the
  detector.
- **Amnesia** (E9.1). A validator that votes against its lock in a later
  view signs no two statements for one slot. Can a fork happen that way,
  beyond the fault bound, and what would catch it?
- **Split proposals** (D-221). A leader that sends one block to some
  validators and another to the rest is caught only where one node receives
  both. Should nodes relay or fetch proposals?
- **The devnet.** Honest code never equivocates. How does a live network
  show the whole path?

## Options considered

The simulator:

1. **An accountability monitor:** every simulated node runs D-221's detector
   over what it receives, and each run checks it against a ground truth
   kept apart from it.
2. **Scenarios only:** add Twins scenarios and count evidence afterwards.
3. **Leave it to the node tests.**

Amnesia:

1. **Model it in TLA+, then record** what evidence would catch it.
2. **Specify lock-violation evidence now,** in M9.
3. **Record it without a model.**

Split proposals:

1. **Record them as harmless alone.**
2. **Relay signed proposals** between nodes.
3. **Fetch the proposal** a vote names when it is unknown.

The devnet:

1. **A fault-injection build:** a cargo feature, off by default and never
   released, adds `run --fault double-vote=VIEW`.
2. **A rogue client** that sends votes signed with a validator's key.
3. **Node tests only.**

## Decision

Option 1 of each, decided 2026-11-27 (E9.5).

- **The monitor** (`sim::scenarios::accountability`).
  - Each simulated node runs D-221's rules: the first proposal, vote and
    state claim each member sent it, per slot; only statements sent by
    their own signer; a second, different statement verified with the
    first, and a forged remembered one replaced by the genuine one. A crash
    forgets it all.
  - Kept apart, a ground truth: every distinct statement a node received
    per slot in each incarnation, each signature checked on its own.
  - Every run checks, besides the existing safety and liveness checks:
    - `FalseCatch`: a node caught something the ground truth does not hold,
      or caught an honest validator;
    - `Uncaught`: a node received two genuine conflicting statements in one
      incarnation and did not catch them;
    - an honest node that signs two state claims for one slot, as for
      proposals and votes (D-218).
  - The report counts, per run and per kind, the equivocations Twins
    signed, those whose halves both reached honest nodes, and those caught.
  - Slashing is execution's: `orderbook/tests/accountability` runs the
    rules, now including a third of the power caught together losing its
    whole bond (with D-224) while the other two thirds lose nothing and run
    on.
- **Amnesia: modelled, then recorded** (`spec/tla/Amnesia.tla`).
  - Byzantine validators vote at most once per view, so they never sign
    two statements for one slot, but may ignore their lock and vote in
    views in any order.
  - **Beyond the bound a fork happens** (`amnesia_fork.cfg`, two honest
    and two Byzantine of equal power): Safety is violated with no
    same-slot conflict, so D-218's evidence cannot catch it.
  - **Every such fork leaves a third of the power provably culpable**
    (`amnesia_accountable.cfg`): in each, validators holding at least a
    third of the power signed a lock violation, two votes in views
    v1 < v2 where the block voted in v2 justifies a lower view than the
    block voted in v1. Two signed votes and the two block headers prove
    it. An honest validator never signs such a pair: its votes rise in
    view, and each block it votes for justifies at least its lock, which is
    at least every justify it voted for before.
  - **Under the bound it changes nothing** (`amnesia_safe.cfg`, three
    honest and one Byzantine): Safety holds.
  - **Recorded, not built.** Lock-violation evidence needs block headers in
    the evidence and forensics over certificates already committed. That
    is a later milestone's protocol version (Later, in `planning.md`); M9's
    evidence covers what honest nodes can see in one slot.
- **Split proposals: harmless alone.** The simulator shows them: in
  `twins-livelessness` honest nodes received both halves of each split
  proposal between them but never at one node, nothing was caught, and
  nothing forked. A split proposal alone cannot fork the chain: certifying
  both blocks needs more than a third of the power to vote for both, and
  each such pair goes to the same next leader, which catches it as a
  double vote. No
  relay and no fetch.
- **The devnet.**
  - The node crate gains a `faults` feature, off by default, never in a
    release. With it, `run --fault double-vote=VIEW` makes the first vote
    the node sends at a view of at least `VIEW` be followed by a second,
    signed past the safety journal for another block, and both are sent to
    every peer. The ordinary binary refuses the flag.
  - `scripts/devnet.py --equivocate` builds that binary aside, runs it as
    v3 of a version 5 devnet, and builds the ordinary one again in its
    place. It checks that honest nodes catch v3 and admit the evidence,
    that every node slashes it the same (7,500 of 10,000 at 75%), that the
    next epoch's set is v0 to v2 on every node with v3 following, and that
    transactions commit on all four after the boundary. It runs in CI.
  - CI also runs clippy on the `faults` build.
- **Found and fixed.** D-221 says `/status` reports what evidence did, but
  the counters never reached the JSON. `/status` now has `evidence`
  (`detected`, `admitted`, `held`, `refused`), `registrations` (`admitted`,
  `held`, `refused`) and `claims_refused`.
- **Found and fixed by D-224.** Shares rounded down left a third of the power
  at 999,999,999 ppb, short of everything; they now round up.
- **D-219 accepted.** Its confirmation is met: the rate, freezing and
  raising, burning, removal and the permanent bar in execution tests, and
  the simulator's scenarios.

## Consequences

- **Good.** M9 is done: version 5 catches what one node can see, slashes it
  by rule, removes it for good, and never touches an honest key, across
  every simulated crash, restart, partition and Byzantine behaviour.
- **Good.** The amnesia question has an answer, not a guess: the fault
  bound can be broken without a same-slot conflict, and when it is, a third
  of the power is provably to blame by evidence that exists.
- **Good.** The devnet shows the whole path on real processes in CI.
- **Bad.** Lock violations are not evidence yet: a coalition above the
  bound that forks by amnesia is not slashed in version 5.
- **Bad.** Equivocations whose halves reach different nodes are not caught
  (in `competing-forks`, one vote pair of 8). Relaying would close that,
  at a cost on every message.
- **Bad.** A second binary to build in CI; the feature must stay out of
  releases by review.

## Confirmation

`sim/tests/catalog` over 39 scenarios, with no `FalseCatch` or `Uncaught`;
`seven-two-faulty` catches all 4 vote and 4 proposal equivocations;
`competing-forks` catches votes; `twins-livelessness` catches no split
proposal and forks nothing. TLC: `amnesia_fork` violated, `amnesia_accountable`
and `amnesia_safe` passing, two TLA mutants caught. `scripts/devnet.py
--equivocate` in CI.
