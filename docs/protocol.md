# Consensus protocol: pipelined HotStuff-2

Status: SPEC-01 and SPEC-02 complete, updated 2026-10-31. All design decisions
are made and the TLA+ safety model check passes (see
[safety model check](#safety-model-check)), which closes M0. This document is the
protocol contract for the consensus reducer.

## Sources

- Malkhi and Nayak, *Extended Abstract: HotStuff-2: Optimal Two-Phase Responsive
  BFT*, Cryptology ePrint Archive 2023/397. The local copy is
  [`articles/hotstuff-2.pdf`](articles/hotstuff-2.pdf) (7 pages). The ePrint page labels it an extended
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
6. **Adaptive leader wait.** The paper's leader waits a fixed `P_pc + Δ`. Here the
   wait is `max(2Δ, timer/3)` and grows with timeout backoff, so progress
   resumes even if the configured `Δ` underestimates real delay (see
   [view timer](#view-timer)). This affects liveness only.
7. **Halt on conflicting certificates.** Two valid certificates for different
   blocks in one view prove the `3B < W` assumption is broken (or a bug). The
   node records evidence and stops voting and proposing instead of choosing one.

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
| `halted` | Set when conflicting certificates or a conflicting commit are detected | Yes, with the evidence |
| `committed_tip` | Last committed block | Yes, via the finality record |
| Vote and timeout collectors | Partial certificates keyed by `(view, block_id)` or `view` | No |

## Messages

| Message | Signed statement | Routing |
| --- | --- | --- |
| `Proposal { block, entry_tc: Option<TC>, signature }` | `(context, epoch, round, block_id)` | Broadcast by `leader(round)` |
| `Vote { epoch, view, block_id, voter, signature }` | `(context, epoch, view, block_id)` | To `leader(view + 1)` |
| `Timeout { epoch, view, sender, signature }` plus the sender's `high_qc` (D-69) | `(context, epoch, view)`; `high_qc` is outside the signature and authenticates itself | Broadcast |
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
| E1 | Enter view `v` | `v > current_view` | `current_view := v`; reset vote collectors below `v - 2` and timeout collectors below `v`. | Cancel the old view timer; arm `ViewTimer(v)`. If the entry was `Tc(v-1)`: send `NewView(v, high_qc)` to `d13(v)` unless self; if self is `d13(v)`: P1; if self is `backup(v)`: arm `Backup(v)` at `wait(high_qc) + 2Δ`. If the entry was `Qc(v-1)` and self is `onTrack(v)` after `B_{v-1}`: P1 (once `B_{v-1}` is known, D-102). |
| P1 | Leader starts view `v` | self is `leader(v)` | — | If `high_qc.view == v - 1`: P2 now. Otherwise arm `LeaderWait(v)` at `entry_time + wait(high_qc)` (see [view timer](#view-timer)). |
| P1a | `high_qc` rises while waiting | `current_view == v`, not yet proposed in `v` | — | If `high_qc.view == v - 1`: P2 now. Otherwise move the `LeaderWait(v)` deadline to `entry_time + wait(high_qc)`; if that time has passed, P2 now. |
| P1b | `LeaderWait(v)` fires | `current_view == v`, not yet proposed in `v` | — | P2. |
| B1 | `Backup(v)` fires (D-102) | `current_view == v`, entered by `TC_{v-1}`, no valid proposal for `v` seen | — | P2. |
| P2 | Propose in view `v` | not `halted`; `v > last_proposed_view` | Intent: `last_proposed_view := v`. | On track, wait up to Δ for the votes of validators at risk of dropping out of the activity window (D-103). Request a payload; build `B` with `parent = high_qc.block`, `round = v`, `justify` = the QC for `high_qc.block` from every vote collected (D-103); attach `entry_tc = TC_{v-1}` exactly when the view was entered by it. Persist, then sign, then broadcast. |
| V1 | Valid proposal for `B` in round `v` | Without `entry_tc`: `B.justify.view == v - 1` and `proposer == onTrack(v)` after the parent. With `entry_tc == TC_{v-1}`: `proposer` is `d13(v)` or `backup(v)` (D-102). Ancestry and payload available (else emit fetch and buffer) | — | Run T1 on `B.justify` and T2 on `entry_tc`, then V2. |
| V2 | Vote decision | not `halted`; `v == current_view`; `v > last_voted_view`; `B.justify.view >= locked_qc.view` | Intent: `last_voted_view := v`, `locked_qc := B.justify`. | Persist, then sign, then send `Vote` to `onTrack(v + 1)` after `B`, `d13(v + 2)`, and `B.proposer` (D-98, D-102). |
| Q1 | Valid vote for `(v, block_id)` | `v` within two views below and `VOTE_WINDOW` above `current_view`; no duplicate voter | Add to the collector, also after quorum and before the block is known. | Once at quorum power, if self is `onTrack(v + 1)` (from `v + 1 >= current_view`), `d13(v + 2)` (from `v + 2 >= current_view`), or `B.proposer` (from `v + 1 >= current_view`): form `QC_v`, then T1; if not `onTrack(v + 1)`, arm `Relay(v)` for Δ. |
| R1 | `Relay(v)` fires (D-98) | `current_view <= v + 1` | — | Broadcast `NewView(v + 1, QC_v)`. |
| O1 | `ViewTimer(v)` fires | not `halted`; `v == current_view` | Intent: `last_voted_view := max(last_voted_view, v)`. | Persist, then sign, then broadcast `Timeout(v)` with the current `high_qc` attached. Re-arm a retransmission timer; retransmissions attach the `high_qc` current at the time. |
| O2 | Valid `Timeout(w)` from another validator | First, for any `w`: if the attached `high_qc` is a valid QC, T1 on it (D-69). Then: `w >= current_view`; no duplicate sender | Add to the collector for `w`. | At weak-quorum power with no own timeout for `w`: send own `Timeout(w)` as in O1. At quorum power: form `TC_w`, then T2. |
| N1 | Valid `NewView(v, qc)` | — | — | T1 on `qc` (for the leader it gathers `high_qc`; for others it carries a relayed QC). |
| C1 | Commit check on certified block `B'` with parent `B` | `B'.round == B.round + 1`, i.e. `B'.justify.view + 1 == B'.round` | — | If `B` is above `committed_tip`: emit `PersistFinality` for `B` and every uncommitted ancestor, in height order. Missing ancestors produce fetch effects; commit waits for them. If `B` does not extend `committed_tip`: H1. |
| H1 | Two valid QCs with equal `(epoch, view)` and different `block_id`, or a commit that does not extend `committed_tip` | — | `halted := true`. | Persist the evidence and the flag atomically. Stop voting, proposing, and timing out; keep committed history and keep answering sync requests. Leaving this state requires operator action. |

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
targets for denial of service; that is accepted for the MVP. This is `d13(v)`.

### Leader reputation (D-102 to D-104)

`sample(v, E)` is the same digest reduced modulo the power of an eligible subset
`E` and walked over `E` in canonical order; `sample(v, everyone) == d13(v)`.

- **Activity.** A validator is active after block `P` at height `H` if it signed
  the `justify` QC of one of the last `W = 10` blocks of `P`'s chain (heights
  `H - W` to `H - 1` certified). Genesis counts everyone for the first `W`
  heights. It is a function of the chain, carried per block from the parent.
- **On track.** `onTrack(v)` after `P = B_{v-1}` is `d13(v)` if that validator is
  active; otherwise `sample(v, active \ {P.proposer})` (all active if that leaves
  none). Active validators keep exactly their D-13 views.
- **After a timeout certificate.** `d13(v)` leads; `backup(v) = sample(v,
  everyone \ {d13(v)})` proposes too if it has seen no valid proposal `2Δ` after
  its own leader wait.
- **Full QCs.** A leader puts every vote it collected for the parent into its
  `justify`, and on track waits up to Δ for validators that voted the previous
  time it formed a QC and would otherwise not be active after the new block.

## View timer

The view timer for a view entered with `high_qc` at view `q` is (decision D-14):

```text
k        = current_view - q - 1            (saturating; 0 when entered with the previous view's QC)
d_0      = base
d_{j+1}  = min(d_j * 3 / 2, cap)           (integer milliseconds; stop once cap is reached)
timer    = d_k
```

The leader wait after entering by timeout certificate (decision D-22) is computed
from the same `k`, using the leader's current `high_qc`:

```text
wait(high_qc) = max(2Δ, d_k / 3)
```

The leader recomputes the deadline whenever `high_qc` rises (P1a). Without this,
a Byzantine aggregator could reveal a recent certificate to some honest nodes but
not to the leader: those nodes would run short timers while the stale leader
waited out a long one. Their `NewView` messages carry that certificate to the
leader, which shrinks its wait to match the shortest honest timer.

Defaults, all bound in protocol config: `base` = 1000 ms, `cap` = 30000 ms,
`Δ` = 250 ms. Genesis validation requires `base >= 4Δ` and `cap >= base`.
Observing a QC resets `k` for the next view entered.

## Liveness argument

Assume time is after GST with actual delay bound `δ`, and an honest `leader(v)`.
The argument is on paper; it is tested in the simulator (M3), not model-checked.

- **Entered with `QC_{v-1}`.** Every honest lock comes from a proposal in a view
  `<= v - 1`, so its view is `<= v - 2`. Every honest node in view `v` votes.
- **Entered with `TC_{v-1}`.** The first honest node to enter `v` broadcasts the
  TC; every honest node enters within `δ` and sends `NewView` with its `high_qc`,
  which is at least its lock. A wait of at least `2δ` from the leader's own entry
  therefore collects every honest `high_qc`. Locks cannot change before voting in
  `v`, so the leader's `justify` is ranked at least as high as every honest lock.
  A certificate withheld by a Byzantine aggregator and revealed later can raise an
  honest node's `high_qc`, but not its lock.
- **Timer bound.** Honest nodes enter `v` up to `δ` before the leader. The
  proposal reaches them by `wait + δ` after the leader's entry, so each honest
  timer must exceed `wait + 2δ`. If some honest node holds `QC_{v-1}` (the
  second collector or the proposer may form it, D-98), its relay reaches the
  leader within `Δ + δ` and P1a proposes at once, before any honest timer of at
  least `base >= 4Δ` expires. Otherwise every honest `k >= 1` and every honest
  timer is at least `1.5 · base`.
  - If `δ <= Δ`: the wait is at least `2Δ >= 2δ`. When it equals `2Δ`, honest
    timers satisfy `1.5 · base >= 6Δ > 2Δ + 2δ`. When it equals `d_k / 3`, the
    leader's `k` is at most every honest `k` after P1a, so honest timers are at
    least `d_k > d_k / 3 + 2δ`. Progress needs only `base >= 4Δ`.
  - If `δ > Δ` and no Byzantine node is interfering with QC propagation: after
    consecutive failed views, `d_k` grows until `d_k / 3 >= 2δ`, which also gives
    `d_k > d_k / 3 + 2δ`. This requires `cap >= 6δ`, so the defaults recover from
    real delays of up to 5 s. If Byzantine nodes keep revealing recent
    certificates to keep `k` small, adaptation is not guaranteed; progress then
    relies on `δ <= Δ`.
- **Commit.** Direct commit of the block from view `v` needs the views `v` and
  `v + 1` to have honest leaders and the QC of `v + 1` to form, which the leader
  of `v + 2` or that of `v + 3` (the second collector) can do: the leader
  pattern `H H H` or `H H F H` (D-98, D-101). This is the BeeGees limitation;
  the MVP accepts it. Commits arrive in expectation rather than within a fixed
  worst-case number of views; the simulator's bound uses `K` views for the
  pattern to occur with probability `1 - 10^-9`.
- **Reputation (D-105).** Views entered by a timeout certificate keep `d13(v)`,
  and on-track views keep it whenever that validator is active, so only views of
  inactive validators change hands, to active ones. Once every honest validator
  that is up is active, each view's leader is honest with probability at least
  `p`, as without reputation. Honest on-track leaders' full QCs, with the wait
  for validators at the edge of the window, make that so within `W` views after
  GST, so the bound becomes `(1 + W + K) · (cap + 2Δ)`. With crash faults only,
  a down validator stops being chosen once the window passes, and its views stop
  timing out.

- **Views split by a missing QC (D-69).** An honest node can enter a view
  through a QC the others never received: the message that carried it was lost
  before GST, or a Byzantine leader showed its proposal to that node alone (the
  simulator's `lock-split` scenario, which without this rule never commits
  again). Timeouts only sign the view, so on their own they cannot reunite the
  views. Each timeout therefore carries the sender's `high_qc`, and receivers
  run T1 on it, so one timeout from the advanced node moves every honest node
  into its view within `δ`, and the TC argument above applies from there.

Timers are re-aligned at every view entry by the broadcast timeout certificate,
which is the mitigation for the timer-doubling desynchronization attacks reported
against HotStuff pacemakers. The simulator must include that attack schedule.

## Encodings and signed bytes

All values use the canonical codec (decision D-11). `‖` is concatenation.

```text
ProtocolContext   = chain_id [32] ‖ protocol_version u16
chain_id          = BLAKE3(ProtocolConfig domain, canonical genesis config)
protocol_version  = 0, 1 or 2, fixed by genesis (D-123, D-154)

VoteStatement     = context ‖ epoch u64 ‖ view u64 ‖ block_id [32]
TimeoutStatement  = context ‖ epoch u64 ‖ view u64
ProposalStatement = context ‖ epoch u64 ‖ round u64 ‖ block_id [32]
signature         = Ed25519(BLAKE3(<Vote|Timeout|Proposal>Signature domain, statement))
```

Every Ed25519 signature in the protocol (statements, transactions, state votes,
network identities) is valid under ZIP-215 (decisions D-137, D-139): the public
key `A` and `R` may be any encoding of a curve point, canonical or not; `s` must be
below the group order `L`; and with `k = SHA-512(R ‖ A ‖ digest) mod L`, over the
bytes as sent, `[8][s]B = [8]R + [8][k]A`. Keys whose point has small order are
refused, for signing and for registration; a validator's key must also be the
canonical encoding of its point (D-142), so one point cannot hold two validator IDs. Nodes may check signatures one at a time
or in batches; both accept exactly the same signatures (D-140, D-141).

The genesis config hash and the chain ID are the same value (decision D-24), so
any change to membership, weights, limits, or timing parameters produces a
different chain whose signatures do not verify on this one.

```text
SignerBitmap       = u128; bit i (least significant = 0) is the validator at
                     canonical index i; bits at or above the set size must be 0
CertificateProof   = 0x00 ‖ signature [64] × popcount(signers)   (individual Ed25519,
                     ascending index order); other tags rejected in version 0
QuorumCertificate  = epoch u64 ‖ view u64 ‖ block_id [32] ‖ signers SignerBitmap ‖ proof
TimeoutCertificate = epoch u64 ‖ view u64 ‖ signers SignerBitmap ‖ proof
ParentCertificate  = 0x00 (genesis) | 0x01 ‖ QuorumCertificate
                     | 0x02 ‖ epoch u64   (EpochStart, epoch > 0; version 2, D-166;
                                          versions 0 and 1 refuse the tag)

BlockHeader = parent_id [32] ‖ height u64 ‖ round u64 ‖ epoch u64 ‖ proposer [32]
              ‖ payload_hash [32] ‖ justify ParentCertificate
block_id    = BLAKE3(BlockId domain, context ‖ BlockHeader)
Payload     = u32 count ‖ (u32 length ‖ transaction bytes) × count
payload_hash = BLAKE3(Payload domain, Payload)

Proposal    = BlockHeader ‖ Payload ‖ entry_tc Option<TimeoutCertificate> ‖ signature [64]
Vote        = epoch u64 ‖ view u64 ‖ block_id [32] ‖ voter [32] ‖ signature [64]
Timeout     = epoch u64 ‖ view u64 ‖ sender [32] ‖ signature [64]
TimeoutMsg  = Timeout ‖ high_qc ParentCertificate          (D-69; sent as 0x02)
NewView     = view u64 ‖ high_qc ParentCertificate
```

Certificates carry no validator set hash: the epoch selects the set, and the set
is fixed by the chain ID (decision D-25). The 128-validator limit makes the signer
bitmap a fixed 16 bytes. Consensus treats transaction bytes as opaque; their
format is decision D-17 and is validated by execution. The entry TC is not covered
by the proposal signature because it authenticates itself. A proposal carries an
entry TC only when its `justify` is not from view `round - 1`; a superfluous TC is
rejected so that each proposal has one encoding.

### Genesis

```text
GenesisConfig = protocol_version u16
              ‖ validators Vec<ValidatorEntry>      (id [32] ‖ public_key [32] ‖ power u64)
              ‖ delta_ms u64 ‖ base_ms u64 ‖ cap_ms u64
              ‖ max_tx_bytes u32 ‖ max_block_txs u32 ‖ max_payload_bytes u32
              ‖ max_sync_blocks u32
              ‖ application                         (from protocol version 1, D-123:
                                                     0x00 key-value | 0x01 ‖ ExchangeGenesis,
                                                     see orderbook.md)
              ‖ epoch_length u64                    (from protocol version 2, D-150, D-154)
chain_id      = BLAKE3(ProtocolConfig domain, GenesisConfig)

GenesisHeader = BlockHeader with parent_id = 0^32, height 0, round 0, epoch 0,
                proposer = 0^32, payload_hash = payload_hash(empty Payload),
                justify = 0x00
genesis_id    = block_id(GenesisHeader)
```

The genesis validator set is epoch 0; entries are in ascending ID order and every
key must pass registration (no weak keys). Genesis validation requires
`protocol_version` at most 3 (an exchange needs at least 1, and version 3 needs the
exchange; an epoch length exactly from 2, a positive multiple of 1,000), `delta_ms > 0`, `base_ms >= 4 · delta_ms`,
`cap_ms >= base_ms`, every limit positive, `max_tx_bytes <= max_payload_bytes`,
and every limit at or below its protocol maximum: 64 MiB payload, 1,048,576
transactions per block, 1,024 blocks per sync response. Defaults (decision D-31):
`delta_ms` 250, `base_ms` 1000, `cap_ms` 30000, `max_tx_bytes` 65,536,
`max_block_txs` 10,000, `max_payload_bytes` 4,194,304, `max_sync_blocks` 64.
Genesis is a canonical binary value (decision D-28); a human-readable form is an
M4 tooling concern and must convert to exactly these bytes.

`ParentCertificate` tag `0x00` is valid only in a header whose `parent_id` is
`genesis_id`. It never verifies as a certificate for any other block.

### Protocol version 2 (D-154 to D-160)

Version 2 is the first step of M6. A chain's version is fixed by its genesis; every
decoder takes the genesis version, limits and (from version 2) epoch length, so each
version has one encoding and version 0 and 1 bytes are unchanged (D-154). Version 2
is opt-in until E6.5 (D-158).

```text
GenesisConfig v2 = GenesisConfig v1 ‖ epoch_length u64     (D-150: a positive multiple of 1,000)
BlockHeader v2   = parent_id [32] ‖ height u64 ‖ round u64 ‖ epoch u64 ‖ timestamp u64
                   ‖ proposer [32] ‖ payload_hash [32] ‖ justify ParentCertificate
GenesisHeader v2 = as before, timestamp 0
Payload v2       = as before; each entry is kind u8 ‖ body:
                   0x00 ‖ Transaction                     (D-157)
                   0x01 ‖ SetChange                        (D-149, executed from E6.3)
SetChange        = next_epoch u64 ‖ validators Vec<ValidatorEntry> ‖ signers SignerBitmap
                   ‖ signatures Vec<[64]>                 (count = popcount(signers), D-160)
SetChangeStatement = context ‖ epoch u64 ‖ next_epoch u64 ‖ set_hash [32]
set_hash         = BLAKE3(ValidatorSet domain, next_epoch u64 ‖ validators)
EpochRecord      = epoch u64 ‖ first_height u64 ‖ validators Vec<ValidatorEntry>
                   ‖ closing Option<block_id>             (set hash derived, D-160)
StateClaim v2    = StateClaim ‖ next_set_hash [32]         (at heights k · epoch_length, k > 0, D-159)
```

`SetChangeStatement` is signed in the `set-change-signature` domain
(`sagittarius 2026-11-13 v0 set-change-signature`).

Timestamps (D-138, D-155) are milliseconds since the Unix epoch. A version 2 block
is valid only with a timestamp above its parent's; a header without one (version 2)
or with one (versions 0 and 1) is refused. A validator does not vote for a block whose
timestamp is more than `MAX_CLOCK_AHEAD` = 500 ms ahead of its own clock; the block
stays in its tree, so the other validators may still certify it. A proposer stamps the
later of its clock and its parent's timestamp plus 1 ms. The runtime hands the reducer
its clock reading with each message and each batch (D-156).

A transaction's payload entry is `0x00 ‖ Transaction`, so a submitted transaction may
be at most `max_tx_bytes − 1` bytes; mempools and gossip carry bare transactions and
the block builder adds the kind (D-157). Fills in `/trades` and `/account/{id}/trades`
and committed transactions in `/tx/{id}` carry their block's `time` (`null` before
version 2).

Set changes execute in both applications (D-161 to D-164). Executed state holds a system
section, two elements in the root's multiset hash beside the application's:

```text
0x10 ‖ epoch u64 ‖ validators Vec<ValidatorEntry>        the current epoch's set
0x11 ‖ next_epoch u64 ‖ validators Vec<ValidatorEntry>   the pending set, if any
Receipt (both applications) = … | 0x05 ‖ outcome u8
outcome = 0 pending | 1 wrong epoch | 2 already pending | 3 invalid set
        | 4 no quorum | 5 bad signature | 6 removed key (version 5, D-219)
Snapshot = 0x03 ‖ toy contents ‖ System | 0x04 ‖ exchange contents ‖ System
System   = epoch u64 ‖ current Vec<ValidatorEntry> ‖ pending Option<Vec<ValidatorEntry>>
```

The block at height h belongs to epoch `(h − 1) / L`. Executing the first block of an
epoch moves the pending set, or with none the same validators, into the current one.
A set-change entry is checked in the order of its outcomes: it must name the next
epoch, nothing may be pending, the set must be valid as genesis requires (keys under
D-142 included), its signers must be members of the current set holding quorum power,
and every signature must verify over `SetChangeStatement` for the current epoch; then
it becomes pending. A body that does not decode is `Malformed`, and any other kind of
entry too. The boundary claim's `next_set_hash` is the hash of the pending set, or of
the same validators, for the next epoch.

### Protocol version 3 (D-203)

Version 3 is version 2 with commitment 2 certified: at every certified height each
validator signs the state tree's root (D-202) beside the `LtHash16` root, and certified
checkpoints carry both certificates ("State certificates and checkpoint sync" below).
Nothing else in the encodings changes: the genesis is version 2's with
`protocol_version` 3, and it must run the exchange, whose state the tree is. Since M8
closed (E8.7) version 3 is the exchange's default (D-207); the key-value application keeps
version 2, and version 2 chains are unchanged.

```text
StateClaim (commitment 2) = height ‖ block_id ‖ 0x02 ‖ tree root [32] ‖ next_set_hash (boundary heights)
SnapshotOffer v3          = SnapshotOffer v2 ‖ tree_certificate StateCertificate
```

### Protocol version 4 (W4, D-209, D-212)

Version 4 is version 3 with wallet accounts: two more payload entry kinds, `0x02` a wallet
action (an Ethereum or Solana wallet approving or revoking an agent key) and `0x03` an
agent transaction (an approved Ed25519 key placing and cancelling orders for a wallet
account), one more state element, and two more receipts. Consensus is unchanged: entries
stay opaque to it. Like version 3 it needs the exchange. The encodings, what the wallets
sign and the admission rules are in [orderbook.md](orderbook.md#wallet-accounts-and-agents-w4-d-209-d-212).
Version 4 has been the exchange's default since W4.7 (D-216); version 3 chains are
unchanged.

### Protocol version 5 (M9, D-217 to D-220)

Version 5 is version 4 with accountability. A validator's power still comes from D-149's
set changes, but every member must be registered with an operator account and bonded. A
validator that signs two conflicting proposals, votes or state claims for one slot can be
caught by evidence, a payload entry anyone may submit. It is then slashed at a correlated
rate, its funds are burnt, and its key leaves the set at the next boundary, for good.

- **New entry kinds:** `0x04` evidence and `0x05` operator registration.
- **Consensus is unchanged:** entries stay opaque to it, and timeouts and set-change
  signatures are not offences.
- **What does change:**
  - the set that takes over at a boundary is the pending (or current) set minus caught
    keys and members below the minimum bond, and the boundary claim's `next_set_hash`
    names it;
  - a set change naming a caught key is refused (outcome 6);
  - with no member left the chain halts at the boundary.
- **Where it is specified.** The encodings, the rules and the rates are in
  [orderbook.md](orderbook.md#stake-evidence-and-slashing-m9-d-217-to-d-220). Version 5
  needs the exchange. It is specified (E9.2). Nodes run it from E9.3 with bonds from
  genesis: evidence is caught, slashed and burnt, and its offender removed. From E9.4
  (D-222) validators register, bond and unbond, and unbonded funds return by themselves.
- **Nodes (D-221).** Not consensus rules, but every honest node's:
  - each node remembers the first proposal, vote and state claim each member sent it per
    slot, in the current and previous epoch, and turns a second, different one into
    evidence when both verify;
  - evidence and registrations (D-222) are admitted by execution's own checks, at most 64,
    one per kind and validator, written durably before they are held, gossiped in
    `Entries` until committed, and proposed first after a set change;
  - before signing a state claim a node journals it durably, and refuses to sign a
    different claim for a slot it signed.
- **Verified (E9.5, D-223).** The simulator runs the detector on every node of every
  scenario against a ground truth; a fault-injection build double-votes on a version 5
  devnet in CI and is caught, slashed and removed on every node. Lock violations
  ("amnesia") are modelled, not yet evidence.

### Toy transactions (decision D-17)

Payload entries are opaque to consensus. The MVP executor reads each entry as:

```text
Transaction  = sender [32] ‖ nonce u64 ‖ body bytes ‖ signature [64]
TxPreimage   = context ‖ sender [32] ‖ nonce u64 ‖ body bytes
tx_id        = BLAKE3(Transaction domain, TxPreimage)
signature    = Ed25519(BLAKE3(TransactionSignature domain, TxPreimage))
account_id   = BLAKE3(AccountId domain, sender)
```

`body bytes` is length-prefixed like every byte string. The whole encoded
transaction must fit in `max_tx_bytes`.

### Sync and the message envelope

```text
SyncRequest  = request_id u64 ‖ (0x00 ‖ block_id [32] ‖ max u32       ancestors
                               | 0x01 ‖ from_height u64 ‖ max u32)    committed range
SyncResponse = request_id u64 ‖ blocks Vec<Block> ‖ tip_qc Option<QuorumCertificate>
               [‖ certificates Vec<StateCertificate>]   (version 2, D-177: present
               only when not empty, at most max_sync_blocks)
Block        = BlockHeader ‖ Payload

ConsensusMsg = 0x00 Proposal | 0x01 Vote | 0x02 TimeoutMsg | 0x03 TimeoutCertificate
             | 0x04 NewView | 0x05 SyncRequest | 0x06 SyncResponse
             | 0x07 Transactions (Payload; D-87: client transactions, not consensus data)
             | 0x08 StateVote | 0x09 SnapshotRequest | 0x0A SnapshotResponse
               (D-127, D-130: outside consensus; the reducer ignores them)
             | 0x0B SetChange (version 2, D-173: a gossiped set-change entry without
               its kind byte; outside consensus)
             | 0x0C Entries (Payload; version 4, D-214: wallet actions and agent
               transactions from clients, each with its kind byte; outside consensus)
```

An ancestors request asks for `block_id` and up to `max - 1` of its ancestors,
newest first, for a node missing a parent. A committed-range request asks for committed
blocks in ascending height from `from_height`, for catch-up (D-60). Storage
answers it (D-66): the blocks up to a batch tip whose commit proof it keeps
(D-65), then the tip's child, with the child's QC as `tip_qc`; at most `max`
blocks in all. The receiver validates every block in order from its finalized
tip, verifies `tip_qc` against the last block, and the ordinary C1 check then
commits the tip: the child's `justify` certifies the tip in the view before
the child's round. A node requests ranges, one at a time from rotating peers,
while it has seen a proposal more than `max_sync_blocks / 2` above its finality
tip (D-67); a range that commits nothing pauses this until a higher proposal.
The runtime reports `FetchFailed` for any fetch without a response in 4Δ
(D-68); it sends each fetch to one connected peer and passes on only that
peer's answer (D-84). `max` and the response length are at most `max_sync_blocks`, and the
encoded `ConsensusMsg` is at most `max(16 MiB, 2 × max_block_bytes + 8 + 4 + 1 +
MAX_QC_BYTES)` bytes (D-76): responders return fewer whole blocks to fit, and a
committed range still ends at a commit proof.

Decoding applies the genesis limits before allocating: payload entry count, entry
length, and total payload bytes; sync block count; and the signature count, which
is the bitmap's popcount and so at most 128. The transport below authenticates
the sender and binds each session to the chain.

### State certificates and checkpoint sync (D-127 to D-130)

```text
StateClaim       = height u64 ‖ block_id [32] ‖ commitment u8 ‖ state_root [32]
                   ‖ next_set_hash [32]   (version 2, boundary heights only: D-152, D-159)
StateStatement   = context ‖ epoch u64 ‖ StateClaim
signature        = Ed25519(BLAKE3(StateSignature domain, StateStatement))
StateVote        = epoch u64 ‖ StateClaim ‖ voter [32] ‖ signature [64]
StateCertificate = epoch u64 ‖ StateClaim ‖ signers SignerBitmap ‖ proof   (as a QC's)
SnapshotRequest  = request_id u64 ‖ above u64 ‖ epoch u64 (version 2, D-171)
SnapshotResponse = request_id u64 ‖ (0x00 | 0x01 ‖ StateCertificate ‖ snapshot Bytes
                   ‖ blocks Vec<Block> ‖ tip_qc QuorumCertificate
                   ‖ epochs Vec<EpochLink> (version 2, at most 1,024)
                   ‖ tree_certificate StateCertificate (version 3, D-203))
EpochLink        = StateCertificate (at a boundary) ‖ next validators Vec<ValidatorEntry>
```

Heights divisible by `CERTIFY_EVERY = 10` are certified (D-128). After
executing one, every validator signs its claim and sends the vote to every
validator; each node assembles a certificate once votes from a quorum of stake
agree on one claim, stores it, and stops if its own claim at that height
differs (D-127). Commitment 1 is the state root `BLAKE3(StateRoot, height ‖
block_id ‖ accumulator)` of D-99 and D-124 (D-129). Commitment 2 (D-202) is the
root of the sparse Merkle tree over the exchange's elements (`orderbook.md`),
bare: the statement already names the height and the block. On protocol version 3
(D-203) every validator signs both claims at each certified height, one certificate
per commitment; a node whose own root differs under either stops. A claim is encoded
the same way under either commitment, the next set's hash included at a boundary on
both; the boundary claims that prove epoch changes (D-152) are commitment 1's. Earlier
versions certify commitment 1 only, and a vote or certificate under a commitment the
chain does not certify is refused. Votes for a height and commitment already
certified, more than 1,000 heights ahead of the node, or a second vote from one
validator for one height and commitment are dropped; one vote per commitment is not a
conflict. Nothing here feeds the reducer, so the
safety argument and the TLA+ model are unchanged; a certificate's trust is a
quorum's, exactly as a QC's.

A checkpoint offer (D-130) carries the certificate, the `ExecutorSnapshot`
bytes at its height (at most 128 MiB), and a committed range in the D-66
format from `W - 1` heights below it to a batch tip and the tip's child. The
receiver checks the certificate, the range by anchored validation and the
commit rule, that the certified block is in the range, that the range holds
the `W` blocks up to the checkpoint (or starts at height 1), and that the
snapshot restores to the certified root; it then replaces its finalized
history with the range. At start-up a node asks connected peers in turn for
a checkpoint more than `snapshot_sync_gap` above its tip and takes the first
that checks.

On version 2 chains the request names the epoch the asker holds, and the offer
proves each later epoch's set up to the checkpoint's (D-171): link `e` is the
state certificate at `e`'s boundary, signed by `e`'s set, and the set its
`next_set_hash` names. The asker checks the links in order from its own set,
then the checkpoint and its range under the checkpoint epoch's set (the range
ends at the boundary, with its bridge, when the checkpoint is one), and records
the epochs with the new base in one transaction. A checkpoint at a boundary
leaves it at the start of the next epoch, rooted at the closing block. It
refuses a link that contradicts an epoch it already holds.

On version 3 chains the offer also carries the commitment 2 certificate at the
checkpoint's height (D-203), and a checkpoint without one is not offered. The
asker checks it under the same set, for the same height and block, and that the
tree it rebuilds from the snapshot (`orderbook.md`, "In the engine") has the
certified root; it stores both certificates with the new base.

### Transport (D-75 to D-77)

```text
prologue   = "sagittarius v0 noise" ‖ ProtocolContext
handshake  = Noise_XX_25519_ChaChaPoly_BLAKE2s, prologue as above
  -> e
  <- e, ee, s, es, Identity(responder)
  -> s, se, Identity(initiator)
Identity   = consensus_key [32] ‖ signature [64]
signature  = Ed25519(BLAKE3(NetworkIdentity domain, ProtocolContext ‖ noise_static_key [32]))
transport  = (u16 length ‖ Noise ciphertext)*, at most 65 535 bytes each; plaintexts
             concatenate into the frame stream
frame      = u32 length (big-endian) ‖ ConsensusMsg
```

A peer is accepted if the signature covers the Noise static key it proved in
the handshake for this chain; its ID, derived from its key as validator IDs
are, is the sender of every message on the session. Any node may connect: the
node counts consensus messages only from the set of the epoch they name, and
answers sync and checkpoint requests within per-peer budgets (D-170). Each frame's length
is checked against the cap for its tag (the first body byte) before the body is
read: a proposal is bounded by `max_block_bytes` plus an entry TC, a sync
response by the cap above, and the other kinds by their fixed worst case at 128
validators. An unknown tag, an oversized frame, or a body that does not decode
exactly closes the session.

Delivery is per-session ordered and best effort. A node dials every peer it
has an address for; when both of a pair dial, both keep the session the lower
ID dialed, and the higher waits up to a second before dialing. Peers are added
as they connect, up to 256 (D-170). Broadcasts reach the current epoch's
validators.
Each peer has a bounded outbound queue that outlives sessions (a send into a
full queue is dropped and counted) and a bounded inbound lane (a peer whose
lane is full is not read, so TCP pushes back on it alone). Frames being written
when a session dies are lost; the protocol recovers through timeouts, D-69, and
range sync, as in the simulator's model before GST.

### Local storage (D-78, D-79)

Not consensus data, but versioned and covered by golden vectors.

```text
MANIFEST = "sagittarius data v0\n" "chain " <chain_id, 64 lowercase hex> "\n"
           "protocol " <protocol_version, decimal> "\n"
frame    = len u32 ‖ seq u64 ‖ crc32c(len ‖ seq) u32 ‖ SafetyRecord [len] ‖ crc32c(all before) u32
```

`crc32c` is CRC-32C (Castagnoli, reflected, initial value and final XOR
`0xFFFFFFFF`; check value `0xE3069283`). Sequences start at 1 and step by one
within the file; a compacted journal starts at its last record's sequence.

### Toy state root and checkpoints (D-99, D-100)

Local and uncertified (D-19); golden vectors `exec_state_root*` and `exec_snapshot`.

```text
element    = 0x00 ‖ account [32] ‖ Bytes(key) ‖ Bytes(value)        (an entry)
           | 0x01 ‖ account [32] ‖ nonce u64                         (a nonce, when > 0)
lanes(e)   = BLAKE3 XOF(StateElement domain, e), 2,048 bytes as 1,024 u16 little-endian
acc        = Σ lanes(e) over every current element, lane-wise mod 2^16 (LtHash16)
state_root = BLAKE3(StateRoot domain, height u64 ‖ block_id [32] ‖ acc as 2,048 bytes)
state      = 0x01 ‖ Vec(account ‖ Bytes(key) ‖ Bytes(value)) ‖ Vec(account ‖ nonce u64),
             both in key order
snapshot   = height u64 ‖ block_id [32] ‖ state_root [32] ‖ state
```

A write removes the old element's lanes and adds the new one's. Every 1,000
finalized heights the node stores the snapshot in the block store (the newest two
are kept); on restart it takes the newest whose block is the finalized block at its
height and whose root recomputes from its contents, and replays only later blocks.

## Epochs and reconfiguration

Status: specified 2026-11-13 (D-149 to D-153); the handoff is model-checked in
`spec/tla/Epochs.tla`. Implementation follows in E6.2 to E6.5.

The validator set changes only at epoch boundaries. A change is a payload entry
signed by a quorum of the current set; it takes effect at the next boundary,
after the outgoing set has finalized the boundary block; the incoming set then
starts the next epoch at view 0 on top of that block (D-135).

### Epochs

- Genesis fixes `epoch_length` L, a multiple of the checkpoint interval (1,000)
  and so of `CERTIFY_EVERY` (10). Default 10,000; tests, the devnet and the baseline
  use 1,000 (D-150, D-174). New chains are version 2 unless asked otherwise (D-174).
- Epoch e covers heights e·L + 1 to (e + 1)·L. Its boundary height is
  H_e = (e + 1)·L. Epoch 0 starts on the genesis block.
- Every boundary runs the handoff, whether or not the set changed: epoch e + 1
  always starts at view 0 with the set S_{e+1}, which equals S_e when no change
  was committed.
- Each epoch has an epoch record: number, set, set hash (`validator_set_hash`), first height,
  and, once it has ended, its closing block ID.

### Set changes (D-149)

A set change is a payload entry of kind `0x01` (protocol version 2 gives every
payload entry a kind byte: `0x00` transaction, `0x01` set change; version 1
chains keep untagged entries):

```text
SetChange          = next_epoch u64 ‖ ValidatorSet ‖ SignerBitmap ‖ Vec<Signature>
SetChangeStatement = context ‖ epoch u64 ‖ next_epoch u64 ‖ set_hash [32]
```

- `ValidatorSet` is the full next set, encoded as in genesis: canonical keys
  (D-142), positive powers, at most the D-15 maximum, no duplicate keys or IDs.
  `set_hash` is `validator_set_hash` of that set, the hash the leader schedule uses (D-13).
- The signatures are by validators of the current epoch e over
  `SetChangeStatement` in the new domain `set-change-signature`, checked as one
  batch (D-141). Valid when the signers hold quorum power of S_e
  (`W − ⌊(W − 1)/3⌋`, `quorum_threshold`) and `next_epoch = e + 1`.
- Anyone may submit one; it needs no sender, nonce or fee. There is no
  governance or administrator key.
- Submission (D-173): `sagittarius-node set-change propose | sign | submit` carries
  the statement between the current validators, who each sign offline, and posts the
  assembled entry to `POST /set-change`. A node checks it with the execution rules
  below against its executed state, gossips an accepted entry once as
  `ConsensusMsg::SetChange` (receivers check it the same way and never forward it),
  holds at most 8, and puts the one for the next epoch first in its proposals while
  no set is pending. The node an operator submitted to re-sends that entry every 2 s
  until a set is pending; a re-submission after inclusion answers `pending` (D-176).
- Execution (both applications): the first valid set change for e + 1
  committed at a height of epoch e (at most H_e) becomes the pending set; any
  later one for the same epoch is refused (`AlreadyPending`), as is one for any
  other epoch (`WrongEpoch`), one whose set is invalid (`InvalidSet`), or one
  without quorum (`NoQuorum`). Each gets a receipt like a transaction.
- The pending set lives in a system section of the executed state, covered by
  the state root and the snapshot in both applications, and is cleared when the
  epoch it names begins.

### The boundary (D-151)

Model-checked in `spec/tla/Epochs.tla` (rules B1 to B3):

- **B1 Suffix.** Blocks of epoch e above H_e are valid only with an empty
  payload. They let the boundary block commit when the view after it fails.
  C1 in epoch e finalizes only blocks at or below H_e: a commit whose tip lies
  above H_e finalizes its ancestors up to H_e and nothing above.
- **B2 Closing.** The closing block T_e is epoch e's finalized block at height
  H_e. Its closing proof is a C1 commit of an epoch-e block X at height ≥ H_e
  that descends from T_e: QC(X), the QC of X's child in the next view, and the
  headers from T_e to X (the commit proof's `bridge`, D-168). Every node stores
  it with T_e. The first block of epoch e + 1 has parent T_e, height H_e + 1,
  and as justify `EpochStart(e + 1)`, a certificate without signatures pinned
  to T_e (D-166), which ranks as view 0 for the vote rule, as genesis does.
- **B3 Separation.** Every vote, timeout, proposal, state vote and certificate
  names its epoch and verifies only under that epoch's set. Each epoch has its
  own safety state (last voted view, lock) in the safety journal; the pacemaker,
  leader reputation window and vote buffers start fresh at each epoch; the
  leader schedule uses S_{e+1} and its set hash (D-13 already hashes the set).

A validator of epoch e stops proposing, voting and sending timeouts in epoch e
once it holds a closing proof, after broadcasting once, in a `NewView`, the QC
that committed the closing block (D-178); it keeps answering sync for epoch e. A validator of epoch e + 1 acts in it
once it has executed T_e, which tells it S_{e+1}: the runtime records the handoff
in its store and starts a new reducer for epoch e + 1 rooted at T_e (D-165).
Messages name their epoch; a node drops earlier epochs' messages, buffers the
next epoch's until its handoff, and range-syncs up to its boundary when it sees
them (D-169). The safety journal's records carry their epoch, and each epoch
recovers only its own (D-167):

```text
SafetyRecord = 0x01 ‖ epoch u64 ‖ last_voted_view u64 ‖ last_proposed_view u64
               ‖ locked_qc ParentCertificate ‖ halt Option<HaltEvidence> ‖ authorization
               (format 0, before epochs: 0x00 ‖ the same without the epoch, read as epoch 0)
```

### Proving an epoch change (D-152)

H_e is a certified height. At boundary heights the state claim also names the
next epoch's set hash:

```text
StateClaim = height ‖ block_id ‖ commitment ‖ state_root ‖ next_set_hash (boundary heights only)
```

The state certificate at H_e is signed by a quorum of S_e after executing T_e,
so it proves both that T_e closed epoch e and which set runs epoch e + 1. The
epoch-change proof is that certificate plus S_{e+1} itself; a node syncing by
ranges or from a certified checkpoint chains these proofs from genesis, then
verifies each epoch's blocks and certificates under that epoch's set.

### Followers (D-153)

A node whose key is not in the current set runs as a follower: it syncs,
executes, keeps epoch records and serves reads, and never signs. It becomes a
validator at the start of the first epoch whose set contains its key. A
validator leaving the set becomes a follower and keeps serving sync. Followers
are also the base for a read gateway (W1).

A follower has no reducer (D-172). It asks a connected peer for the committed
range above its finalized tip, one request at a time, and checks the answer as
range sync does but without a block tree: every block anchored by the last
block's QC, the last block's justify a QC for its parent in the view before
(C1), nothing above the epoch's boundary made final. It stores and executes the
blocks, begins the next epoch itself at a boundary, and asks again at once, or
after 4Δ when nothing new came. A node that hears a message of an earlier epoch
from a member of that epoch answers, within its budget, with a `NewView` of its
own epoch (`EpochStart`), so a validator that left the set and missed the
closing commit range-syncs to the boundary (D-169). The committed ranges a follower
pulls carry the state certificates of their heights (D-177): it verifies each under
its epoch's set, compares it with its own root and stores it, so it serves
certificates and checkpoints like a validator. A node that holds a boundary
block but not its epoch's link (a validator that joined there, whose followed
range came before the certificate formed, and to which the closing set's votes
were not sent) asks a peer for the committed range at that boundary and takes
the certificate it carries, at start and 4Δ after it begins an epoch, backing
off to 256Δ while no peer has it; a boundary's certificate is served from its
epoch's proof once retention drops it (D-206).

### Fault assumption across epochs

Each epoch's safety needs Byzantine power below a third of that epoch's set for
as long as nodes sync through that epoch. Keys of a past set that are later
compromised could sign a conflicting closing proof or boundary certificate for
an epoch that already ended; a node refuses a second epoch-change proof for an
epoch it already holds, and syncs from genesis or from a trusted certified
checkpoint (weak subjectivity). From version 5 a second state claim for one
height, a boundary certificate included, is evidence against each signer while its
epoch ended at most the evidence window ago (D-218, D-220); keys compromised after that
are still answered only by weak subjectivity.

Beyond the bound, D-218's evidence is not enough: Byzantine validators that never sign
two statements for one slot can still fork the chain by voting against their locks
("amnesia"). The model shows that every such fork leaves validators holding at least a
third of the power provably culpable by a lock violation, two signed votes whose blocks'
headers show the later one justifying a lower view than the earlier (D-223, see
[amnesia](#amnesia-e95-d-223)). Version 5 does not take that evidence; it is in Later.

### Required cases (verification review, 2026-11-10)

- Cross-epoch replay: B3; tested in E6.4, and under a different set at the M6
  exit gate.
- A live set change accepted only as the specified set-change entry, with a
  quorum of the outgoing set: D-149; tested in E6.3; nodes apply the same checks to
  submitted and gossiped entries (D-173, E6.5).

## Safety model check

The TLA+ model `spec/tla/HotStuff2.tla` encodes the five rules the safety
argument depends on: one vote per view, the vote rule
`B.justify.view >= locked_qc.view`, the lock update `locked_qc := B.justify`,
block validity `round > justify.view`, and the commit check C1, under
stake-weighted quorums. It over-approximates the protocol, so safety in the model
implies safety of the transition table:

- Byzantine validators sign every block in every view.
- Any validator may propose, up to two blocks per view, so every leader may
  equivocate.
- Honest validators may vote in any view above their last vote. View entry,
  timeouts (which only raise `last_voted_view`), the leader wait, `NewView`, and
  halting are omitted.
- Every QC is visible to every node, so commits are evaluated on the global set
  of certificates.

Three state-space reductions keep every reachable configuration of proposed and
certified blocks; the module header gives the argument for each. Votes are kept
as tallied honest power per block, tallies stop at certification, and a proposal
is created together with its first honest vote.

TLC checks `Safety` (committed blocks form one chain), `OneCertificatePerView`
(Lemma 1), `CommitLock` (Lemma 2), `LockMonotonic`, and the fault assumption.
Results with TLC 2.19 (tla2tools v1.7.4), 5 workers, Apple silicon, 2026-10-31:

| Configuration | Validators and power | Views | Distinct states | Depth | Time | Result |
| --- | --- | --- | --- | --- | --- | --- |
| `equal` | 3 honest and 1 Byzantine, power 1 each; W = 4, quorum 3 | 1–6 | 68,630,251 | 19 | 46 min 52 s | Pass |
| `weighted` | Honest 1, 2, 2; Byzantine 2; W = 7, quorum 5 | 1–5 | 26,956,095 | 16 | 13 min 8 s | Pass |
| `heavy` | Honest 1, 2; Byzantine 1; W = 4, quorum 3 | 1–6 | 10,965,672 | 13 | 6 min 39 s | Pass |
| `epochs` (`Epochs.tla`) | Epoch 0: 3 honest, 1 Byzantine; epoch 1: a new 3 honest, 1 Byzantine; power 1 each; boundary at height 2 | 1–4, then 1–2 | 593,235 | 19 | 12 min 45 s | Pass |

The `epochs` row is from 2026-11-13 on the 2-core Linux container. `spec/tla/Epochs.tla`
checks the epoch handoff (rules B1 to B3 of [epochs](#epochs-and-reconfiguration)) on the
same vote rule, lock and C1, with two epochs whose sets have no validator in common.

Re-run 2026-11-10 on a 2-core Linux container: `heavy` and `weighted` pass with the
same distinct-state counts (15 min 50 s and 32 min), and every negative control below
reports its violation. At the M5 exit gate the same day, the full set, run alone,
gave the recorded counts for all three passing configurations (`equal` in 1 h 50 min,
`weighted` in 30 min 58 s, `heavy` in 15 min 37 s) and every expected violation.
At the M6 exit gate (2026-11-22, the same container, run alone apart from test
builds in `heavy`'s first minutes) all twelve
configurations gave their expected outcome with the recorded distinct-state counts:
`equal` in 2 h 11 min, `weighted` in 36 min 37 s, `heavy` in 20 min 35 s, `epochs` in 11 min 17 s, and all eight negative controls and
witnesses.

Both weighted configurations put Byzantine power at the bound `(W-1)/3`. The
four-validator weighted set stops at 5 views: its weights leave only two
validators interchangeable, and growth of about 47 times per view puts 6 views
near 1.5 billion states. `heavy` covers unequal weights at 6 views, with a heavy
honest validator present in every certificate.

Negative controls confirm the checks are not vacuous. TLC must report each as
violated:

| Configuration | Change | Violated |
| --- | --- | --- |
| `nolock` | Vote rule ignores the lock | `Safety`: block 1 commits through block 2, then two honest validators vote for a conflicting block justified by genesis, which commits through its view-4 child. |
| `broken` | 2 honest and 2 Byzantine, so `3B >= W` | `Safety` |
| `witness_commit` | Asserts no block above view 1 commits | `NoCommitAboveView2` |
| `witness_fork` | Asserts certified blocks never conflict | `NoCertifiedFork` |
| `epochs_nocommit` | Epoch 1 may start from any certified block at the boundary height (B2 broken) | `Safety`: epoch 1 commits on a certified boundary block while epoch 0 commits another one |
| `epochs_notruncate` | Epoch 0 finalizes suffix blocks above the boundary (B1 broken) | `Safety` |
| `witness_epoch_commit` | Asserts epoch 1 commits nothing | `NoEpochOneCommit` |
| `witness_suffix` | Asserts epoch 0 certifies nothing above the boundary | `NoCertifiedSuffix` |

### Amnesia (E9.5, D-223)

`spec/tla/Amnesia.tla` asks who can be blamed when the bound is broken. Honest behaviour,
the reductions, blocks and commits are `HotStuff2.tla`'s. Byzantine votes are explicit
instead of free: each Byzantine validator votes at most once per view, so it never signs
two statements for one slot and D-218's evidence never applies, but it may ignore its
lock and vote in views in any order. `Accountable` holds when the chain is safe or the
validators that signed a lock violation hold at least a third of the power; a lock
violation is two votes by one key in views v1 < v2 where the block voted in v2 justifies
a lower view than the block voted in v1. An honest validator never signs one: its votes
rise in view, and each block it votes for justifies at least its lock, which is at least
every justify it voted for before.

| Configuration | Validators and power | Views, blocks per view | Distinct states | Time | Result |
| --- | --- | --- | --- | --- | --- |
| `amnesia_fork` | 2 honest and 2 Byzantine, power 1 each | 1–4, 1 | 12,865 | 3 s | `Safety` violated, as expected: a fork with no same-slot conflict |
| `amnesia_accountable` | 2 honest and 2 Byzantine, power 1 each | 1–4, 2 | 540,181 | 36 s | Pass: every fork leaves a third of the power culpable |
| `amnesia_safe` | 3 honest and 1 Byzantine, power 1 each | 1–4, 2 | 849,821 | 1 min 1 s | Pass: under the bound, safe |

TLC 2.19 (tla2tools v1.7.4) on the 2-core Linux container, 2026-11-28, run alone. In the
fork TLC finds, both Byzantine validators vote in view 2 for a block justified by view 1's
and in view 3 for a conflicting block justified by genesis, each pair a lock violation, and
honest votes complete the certificates on both branches until both commit. Two mutants of the model were caught: no culprits
(`Accountable` violated) and honest votes ignoring the lock (`Safety` violated under
`amnesia_safe`). `amnesia_fork` runs on every change with the other negative controls.

`spec/tla/run.sh` downloads the pinned jar, verifies its checksum, and checks
every configuration against its expected outcome. The model does not check
liveness, the pacemaker, or conformance of the Rust reducer; those are M2 trace
tests and M3 simulator scenarios.

## M0 exit checklist

M0 is complete.

| Item | Decision | Remaining work |
| --- | --- | --- |
| Timer bound and `Δ` | D-22: `Δ` = 250 ms, `base >= 4Δ`, adaptive leader wait | None for M0; simulator scenarios in M3. |
| Conflicting certificates | D-23: record evidence and halt (H1) | None for M0. |
| Signed bytes | D-24, D-25: encodings above | Done in M1: `crates/testkit/tests/vectors/v0.txt`, generated independently by `tools/vectors/gen.py` and reproduced by the Rust types. |
| Review | D-26: TLC model check of safety | Done; see [safety model check](#safety-model-check). |
