# Consensus protocol: pipelined HotStuff-2

Status: SPEC-01 draft, 2026-10-30. Not yet reviewed. This document is the M0
protocol contract for the consensus reducer. M0 closes only after review, the
open items below are resolved, and the scenarios in [verification](verification.md)
have protocol-derived traces.

## Sources

- Malkhi and Nayak, *Extended Abstract: HotStuff-2: Optimal Two-Phase Responsive
  BFT*, Cryptology ePrint Archive 2023/397. The local copy is
  [`2023-397.pdf`](2023-397.pdf) (7 pages). The ePrint page labels it an extended
  abstract; no longer version with a pipelined specification has been published.
- Espresso Systems, *The Espresso Sequencing Network*, ePrint 2024/1189, §5.2.
  Describes HotShot, a pipelined protocol based on HotStuff-2. Used to cross-check
  the pipelined vote, lock, and commit rules derived here.
- DiemBFT v4 / Jolteon (Gelashvili et al., FC 2022): source of the timeout
  certificate pacemaker substituted below.
- Giridharan et al., *BeeGees: Stayin' Alive in Chained BFT*, PODC 2023: known
  liveness limitation of pipelined protocols with rotating leaders.
- Decentralized Thoughts, *What is the difference between PBFT, Tendermint,
  HotStuff, and HotStuff-2?* (2023-04-01): authors' explanation of the view-change
  argument.

## What is taken from the paper and what is derived

Taken directly from HotStuff-2 (paper Figures 1 and 2, Lemma 4.1):

- Certificates are ranked by the view in which they were formed.
- Vote rule: vote for a proposal only if its certificate is ranked no lower than
  the voter's lock, then move the lock to that certificate.
- Two-phase commit: a block is directly committed once it is certified and that
  certification is itself certified in the following phase.
- View change: a leader that entered its view **without** a certificate from the
  previous view waits `P_pc + Δ` to collect every honest node's highest
  certificate before proposing. This wait is what removes HotStuff's third phase.
- The pacemaker is a parameter; the leader wait depends only on its entry bound
  `P_pc`.

Derived for Sagittarius (each needs reviewer sign-off):

1. **Pipelining.** The paper presents one block per view with a separate `vote2`
   phase and states that pipelining is straightforward. Here the second phase is
   the vote on the child block in the next view, as in pipelined HotStuff. The
   paper's double certificate `C_v(C_v(B_k))` becomes `C_{v+1}(B_{k+1})` where
   `B_{k+1}` carries `C_v(B_k)`. HotShot uses the same commit rule.
2. **Lock updates only when voting.** The paper's prose says a party locks "the
   highest certified block to its knowledge", but Figure 1 only updates the lock
   from current-view messages (vote and `vote2`). This spec follows Figure 1: the
   lock moves to a proposal's certificate when the node votes for that proposal,
   and never because a certificate was merely observed. Otherwise a Byzantine
   aggregator could withhold a certificate, reveal it to an honest node after the
   honest leader's wait, raise that node's lock, and block the honest proposal.
   The highest observed certificate is tracked separately as `high_qc` and is
   used only for proposing and reporting.
3. **Pacemaker substitution.** The paper uses the RareSync/Lewis-Pye pacemaker
   (epochs of `t+1` views) to reach `O(n²)` worst-case communication per decision.
   The MVP uses a simpler per-view timeout certificate pacemaker in the DiemBFT v4
   / Jolteon style, with `P_pc = Δ`. This costs `O(n²)` messages per failed view,
   so a cascade of faulty leaders costs more than the paper's bound. MVP
   certificates already carry individual Ed25519 signatures, so the linear
   communication bound does not apply in the MVP anyway.
4. **Stake weights.** `2t+1` parties becomes quorum power `W - (W-1)/3` and `t+1`
   becomes weak-quorum power `W/3 + 1`, with Byzantine power `B` satisfying
   `3B < W` (see [domain model](domain-model.md)).
5. **Explicit view-entry evidence.** A proposal for view `v` must carry either a
   certificate from view `v-1` (its `justify`) or a timeout certificate for view
   `v-1`. Nodes can therefore enter view `v` from the proposal alone, and a
   Byzantine leader cannot pull nodes into an arbitrary future view.

## Definitions

- `QC_v(B)`: signatures on `Vote(context, epoch, v, id(B))` from validators with
  at least quorum power. `rank(QC) = QC.view`. A QC is valid only if
  `QC.view == B.round` once `B` is known.
- `TC_v`: signatures on `Timeout(context, epoch, v)` from validators with at least
  quorum power. All signers sign the same statement, so a future aggregate
  signature can replace the individual signatures without changing the protocol.
- Block validity (in addition to the [domain model](domain-model.md) checks):
  `B.justify` certifies `B.parent`, `B.height == parent.height + 1`, and
  `B.round > B.justify.view`.
- Genesis: round 0, height 0, committed by definition, certified by the dedicated
  `GenesisCertificate` with view 0. The first live view is 1.

## Per-validator state

| Field | Meaning | Durable |
| --- | --- | --- |
| `current_view` | View the node currently participates in | Recomputed from evidence; persisted as a hint |
| `last_voted_view` | Highest view in which the node voted or timed out | Yes, before signing (safety-critical for votes) |
| `locked_qc` | Certificate of the last proposal the node voted for | Yes, atomically with `last_voted_view` |
| `high_qc` | Highest-ranked valid certificate observed from any source | Recommended; recoverable via sync |
| `last_proposed_view` | Highest view in which the node signed a proposal | Yes, before signing (prevents leader equivocation) |
| `committed_tip` | Last committed block | Yes, via the finality record |
| Vote and timeout collectors | Partial certificates keyed by `(view, block_id)` or `view` | No |

## Messages

| Message | Signed statement | Routing |
| --- | --- | --- |
| `Proposal { block, entry_tc: Option<TC>, signature }` | `(context, epoch, round, block_id)` | Broadcast by `leader(round)` |
| `Vote { epoch, view, block_id, voter, signature }` | `(context, epoch, view, block_id)` | To `leader(view + 1)` |
| `Timeout { epoch, view, sender, signature }` | `(context, epoch, view)` | Broadcast |
| `TimeoutCert(TC)` | Carries the timeout signatures | Broadcast; forwarded on first receipt |
| `NewView { view, high_qc }` | None; the QC authenticates itself | To `leader(view)` |
| `SyncRequest` / `SyncResponse` | None; all returned objects are validated | Point to point |

Proposals, votes, and timeouts use distinct signing domains (see
[decisions](decisions.md): BLAKE3 domain separation, Ed25519 over the digest).
Leader election and the timer are defined in the sections after the transition
table.

## Transition table

All guards apply to inputs that have already passed signature, membership, and
structural validation. "Persist, then sign" means the durable intent path in
[architecture](architecture.md): emit `PersistSafety`, wait for the matching
acknowledgment, emit `SignAuthorized`, wait for the signature, then send.

| # | Event | Guard | State update | Effects |
| --- | --- | --- | --- | --- |
| T1 | Valid `QC_w(B)` observed (from a proposal, vote collection, `NewView`, or sync) | — | If `w > high_qc.view`: `high_qc := QC_w(B)`. | Run C1 on `B`. If `w + 1 > current_view`: E1 with entry `Qc(w)`. |
| T2 | Valid `TC_w` received or formed | `w + 1 > current_view` | — | Broadcast `TC_w` (once). E1 with entry `Tc(w)`. |
| E1 | Enter view `v` | `v > current_view` | `current_view := v`; reset vote and timeout collectors below `v`. | Cancel the old view timer; arm `ViewTimer(v)`. If the entry was `Tc(v-1)`: send `NewView(v, high_qc)` to `leader(v)`. If self is `leader(v)`: P1. |
| P1 | Leader starts view `v` | self is `leader(v)` | — | If `high_qc.view == v - 1`: P2 now. Otherwise arm `LeaderWait(v)` for `2Δ`. |
| P1a | `LeaderWait(v)` fires, or `high_qc.view` becomes `v - 1` while waiting | `current_view == v`, not yet proposed in `v` | — | P2. |
| P2 | Propose in view `v` | `v > last_proposed_view` | Intent: `last_proposed_view := v`. | Request a payload; build `B` with `parent = high_qc.block`, `round = v`, `justify = high_qc`; attach `entry_tc = TC_{v-1}` if `high_qc.view != v - 1`. Persist, then sign, then broadcast. |
| V1 | Valid proposal for `B` in round `v` | `proposer == leader(v)`; entry evidence valid (`B.justify.view == v - 1` or `entry_tc` is `TC_{v-1}`); ancestry and payload available (else emit fetch and buffer) | — | Run T1 on `B.justify` and T2 on `entry_tc`, then V2. |
| V2 | Vote decision | `v == current_view`; `v > last_voted_view`; `B.justify.view >= locked_qc.view` | Intent: `last_voted_view := v`, `locked_qc := B.justify`. | Persist, then sign, then send `Vote` to `leader(v + 1)`. |
| Q1 | Valid vote for `(v, block_id)` | self is `leader(v + 1)`; no duplicate voter | Add to the collector. | On reaching quorum power: form `QC_v`, then T1. |
| O1 | `ViewTimer(v)` fires | `v == current_view` | Intent: `last_voted_view := max(last_voted_view, v)`. | Persist, then sign, then broadcast `Timeout(v)`. Re-arm a retransmission timer. |
| O2 | Valid `Timeout(w)` from another validator | `w >= current_view`; no duplicate sender | Add to the collector for `w`. | At weak-quorum power with no own timeout for `w`: send own `Timeout(w)` as in O1. At quorum power: form `TC_w`, then T2. |
| N1 | Valid `NewView(v, qc)` | self is `leader(v)` | — | T1 on `qc`. |
| C1 | Commit check on certified block `B'` with parent `B` | `B'.round == B.round + 1`, i.e. `B'.justify.view + 1 == B'.round` | — | If `B` is above `committed_tip`: emit `PersistFinality` for `B` and every uncommitted ancestor, in height order. Missing ancestors produce fetch effects; commit waits for them. |

The node only votes in its current view. After entering view `v`, votes for
earlier views are never cast, so a node's lock cannot change between sending
`NewView(v)` and voting in `v`.

## Safety argument

Only five rules are safety-critical: one vote per view (`last_voted_view` strictly
increases), the vote rule in V2, the lock update in V2, the block validity rule
`B.round > B.justify.view`, and the commit check C1. Pacemaker, leader wait,
timeouts, and `NewView` affect liveness only. The argument assumes `3B < W` and
that recovery restores durable `last_voted_view` and `locked_qc` exactly.

*Lemma 1 (one certificate per view).* Two quorums share honest power, because
`2·quorum > W + B`. An honest validator votes at most once per view, so two
distinct blocks cannot both be certified in the same view.

*Lemma 2 (adaptation of paper Lemma 4.1).* Suppose `QC_v(B)` and `QC_{v+1}(B')`
exist where `B'` is a child of `B` carrying `QC_v(B)`. Then every certificate
with view `w >= v` certifies `B` or a descendant of `B`.

Proof by induction on `w`. For `w = v` and `w = v+1`, apply Lemma 1. For
`w > v+1`, let `S` be the honest voters of `QC_{v+1}(B')`. Each member of `S` set
its lock to `QC_v(B)` when voting in view `v+1`, and locks never decrease.
`QC_w(C)`'s voters share at least one honest validator `h` with `S`. `h` voted in
`v+1` before voting in `w`, so it voted for `C` only if
`C.justify.view >= v`. Block validity gives `C.justify.view < w`, so by
induction `C.justify` certifies `B` or a descendant, and `C` extends that block.

*Theorem (safety).* Suppose `B` is directly committed by views `(v, v+1)` and `C`
by views `(w, w+1)` with `v <= w`. `QC_w(C)` has view `>= v`, so by Lemma 2 `C`
equals or extends `B`. Every committed block is an ancestor of a directly
committed block, so honest committed histories are prefix-compatible.

## Leader election

`leader(epoch, view)` is a stake-weighted sample (decision D-13):

```text
x      = BLAKE3(LeaderElection domain, set_hash ‖ epoch as u64 BE ‖ view as u64 BE)
r      = x read as a 256-bit big-endian integer, reduced mod W
leader = first validator i in canonical order whose cumulative power through i exceeds r
```

Each validator leads a view with probability `power / W`, up to a bias below
`W / 2^256`. `set_hash` is fixed at genesis, so no participant can grind the
schedule. The schedule is public in advance, which makes upcoming leaders
targets for denial of service; that is accepted for the MVP.

## View timer

The view timer for a view entered with `high_qc` at view `q` is (decision D-14):

```text
k        = current_view - q - 1            (saturating; 0 when entered with the previous view's QC)
d_0      = base
d_{j+1}  = min(d_j * 3 / 2, cap)           (integer milliseconds; stop once cap is reached)
timer    = d_k
```

Defaults: `base` = 1000 ms, `cap` = 30000 ms, both bound in protocol config.
Observing a QC resets `k` for the next view entered.

## Liveness sketch (incomplete; M0 open item)

Assume time is after GST with known delay bound `Δ`, and an honest `leader(v)`.

- **Entered with `QC_{v-1}`.** Every honest lock comes from a proposal in a view
  `<= v - 1`, so its view is `<= v - 2`. Every honest node in view `v` votes.
- **Entered with `TC_{v-1}`.** The first honest node to enter `v` broadcasts the
  TC; every honest node enters within `Δ` and sends `NewView` with its `high_qc`,
  which is at least its lock. Waiting `2Δ` from the leader's own entry therefore
  collects every honest `high_qc`. Locks cannot change before voting in `v`, so the
  leader's `justify` is ranked at least as high as every honest lock. A
  certificate withheld by a Byzantine aggregator and revealed later can raise an
  honest node's `high_qc`, but not its lock.
- **Commit.** Direct commit of the block from view `v` requires `leader(v+1)` to
  form `QC_v` and propose, and `leader(v+2)` to form `QC_{v+1}` and publish it.
  With rotating leaders this needs three consecutive honest leaders after GST.
  This is the BeeGees limitation; the MVP accepts it and records it as a known
  liveness cost. Under stake-weighted sampling each window of three views has
  honest leaders with probability above `(2/3)^3 ≈ 0.30`, so commits arrive in
  expectation rather than within a fixed worst-case number of views.

Still to derive before M0 closes: the minimum view timer duration in terms of
`Δ` and the leader wait, which bounds how small `cap` may be relative to `Δ`.
Nodes with different `high_qc` compute different `k`, so the review must check
that timeout-certificate entry keeps timers aligned enough to avoid the known
timer-doubling desynchronization attacks on HotStuff pacemakers.

## Open items blocking M0 exit

| Item | Current proposal |
| --- | --- |
| Timer lower bound | Derive the minimum timer and the allowed `cap / Δ` ratio from the liveness proof; choose a default `Δ`. |
| Conflicting certificates in one view | Only possible if `3B >= W`. Record both as evidence and halt voting; do not pick one. |
| Signed bytes | Exact canonical encodings of the three signed statements and the proposal envelope (SPEC-02). |
| Review | TLA+ model of this transition table, model-checked for the safety theorem, plus simulator traces for the scenarios in [verification](verification.md) (decision D-16). |
