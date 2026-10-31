# Verification strategy

This is a test specification, not a report of executed consensus tests. There is
no consensus implementation yet. Use Rust unit tests plus `proptest` for
generated schedules and values; preserve failing seeds and minimized traces.

## Invariant test matrix

| Area | Required cases |
| --- | --- |
| Identity/membership | Key-derived ID mismatch; duplicate IDs/keys; wrong ordering; empty/zero-weight set; inactive member; maximum size; checked sum overflow. |
| Quorum math | W=1,2,3,4,5,6,7 gives quorum 1,2,3,3,4,5,5 and weak quorum 1,1,2,2,2,3,3; boundary totals; no double counting; unknown signer. |
| Weighted fault model | Few heavy validators versus many light ones; count quorum without power fails; quorum intersection contains honest power when 3B<W. |
| Encoding/crypto | Golden bytes/hashes; alternate encodings; trailing bytes; bad signatures; chain/version/domain/statement-kind/epoch replay; scheme mismatch; key registration rules. |
| QC | Exact quorum passes; one power unit below fails; bitmap bits beyond the set size; signature count not equal to popcount; unknown proof tag; signature from another epoch or chain ID; wrong block/view. |
| Halting | Two valid QCs for one view halt voting, proposing, and timeouts; the halt flag and evidence survive restart; sync requests are still answered; identical duplicate QCs do not halt. |
| TC | Mixed views/epochs; duplicate sender; one power unit below quorum; signature over a different view or context. |
| HotStuff-2 view change | Leader entering by TC waits `max(2Δ, timer/3)` before proposing; the deadline moves earlier when a `NewView` raises `high_qc`; early proposal when a previous-view QC arrives; genesis rejects `base < 4Δ`; `NewView` with invalid or future QC; QC withheld by a Byzantine aggregator and revealed after the wait raises `high_qc` but not the lock; proposal without valid entry evidence rejected. |
| Genesis/epochs | Forged empty QC rejected; only pinned genesis accepted; arbitrary epoch/set injection rejected; live membership change rejected. |
| Blocks/proposals | Wrong parent/height/QC/view/leader/signature/payload hash; missing ancestors; oversized or unavailable payload; malformed reference batches. |
| Leader election | Same inputs give the same leader; single validator always leads; sampled frequencies track voting power over many views; boundary values of `r` map to the correct validator; changing the set hash changes the schedule. |
| Rounds/timers | Stale and duplicate timers; monotonic views; checked u64 exhaustion; ×1.5 growth reaching the cap; reset after an observed QC; huge `k` does not loop or overflow; old generation after cancellation; invalid evidence cannot advance view. |
| Safety | Same-slot conflicting votes; invalid lock override; cross-fork ancestry; pending write race; failure before/after persistence and signing; duplicate acknowledgments; recovery with exact intent. |
| Commit | Selected protocol's positive and negative traces; conflicting branches; certified child in a nonconsecutive view does not commit; skipped ancestor; duplicate finality; prefix-only extension. |
| Mempool | ID duplicates; per-sender gaps; eligibility; deterministic local policy under same inputs; exact byte/count limits; eviction/replacement; committed removal. |
| Execution | Same ordered history yields same roots/receipts; rejected tx semantics; duplicate apply; wrong block at existing height; crash recovery cursor; stalled executor. |
| Sync/storage | Untrusted response injection; truncation; orphan flood; finalize atomicity; pruning preserves lock/proof dependencies; fetch bounds; recovery resumes correct tip. |
| Evidence | Valid conflicting statements accepted; identical statements and different slots not treated as equivocation; forged signatures rejected. |
| Config/resources | Zero/invalid timeout settings, bad limits, unsupported versions, local path differences do not change consensus; bounded future-view and orphan buffers. |

Every transition that updates a lock or commits a block needs a protocol-derived
positive case and a near-miss negative case. A test duplicating the code's own
predicate is insufficient: use independently specified multi-view traces.

## Simulator contract

```text
Scenario = genesis + protocol_config + seed + schedule + fault_program
Scheduler queue key = (virtual_time, insertion_sequence)
Nodes = N reducers + journals + block stores + executors

while events remain and event_budget not exhausted:
    pop next event; deliver to node or Byzantine actor
    run one transition; schedule each returned effect in stable order
    assert honest committed histories are prefix-compatible
    assert one authorized block per honest voting slot
    assert applied roots match at each common applied height
    assert finalized and applied cursors never regress
save seed, complete events, and state/effect digests
```

This is the harness skeleton for future implementation. The random schedule
generator is outside consensus. A Byzantine actor can equivocate, withhold,
advertise malformed data, replay old messages, and send different proposals to
different peers. It can sign only for compromised keys. Safety assertions compare
honest nodes; faulty actors may report arbitrary local state.

Required scenarios: healthy network; faulty leader; delayed QC; isolated minority;
split with no quorum; partition healing; repeated view changes; lagging recovery;
crash before journal acknowledgment, after acknowledgment, after signing, and
before send; crash during finality/execution persistence; competing valid-looking
forks; duplicate and out-of-order traffic; payload withholding; unequal stake;
resource floods; the two-phase HotStuff livelessness schedule from the Twins
liveness study, which the HotStuff-2 leader wait must defeat. Exceeding the Byzantine bound is a separate negative-assumption
experiment, not a failure of the claimed model.

## Safety and progress criteria

Safety is prefix compatibility at **every event**, not merely equality at the
end. No two honest nodes may finalize different block IDs at the same height.
Also check that no node signs conflicting statements across a simulated restart.

Before configured GST, delivery may be arbitrary. After GST, enforce a finite
delay bound Δ between honest nodes, eventual delivery/retransmission, responsive
honest quorum power, fair local scheduling, and sufficient timer duration. The
protocol-specific progress bound must be derived in M0 and used to set a finite
test deadline. A harness with perpetual post-GST drops does not test eventual
synchrony. No progress is required while quorum power is unavailable.

Property tests cover event interleavings, membership/weight distributions,
canonical encoding round trips, signer-set permutations, recovery equivalence,
and deterministic replay. Minimized counterexamples become fixed regression
cases. Small-state exhaustive exploration is a useful additional check for view
change/locking, but finite tests do not establish a general safety proof. The
TLA+ model in `spec/tla/` is that check for the lock and commit rules (see
[protocol](protocol.md#safety-model-check)); its counterexample for the no-lock
variant is a ready-made negative trace for the reducer.

## Performance evidence

After correctness gates pass, measure proposal-to-finality, submission-to-applied
receipt, transactions/bytes per second, view-change duration, catch-up duration,
queue depth, CPU, and memory. Report p50/p95/p99 and workload/topology/configuration.
Simulator speed is not network throughput. Consensus finality latency excludes
application work unless explicitly reported as end-to-end latency.
