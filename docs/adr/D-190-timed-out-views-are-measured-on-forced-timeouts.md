---
id: D-190
title: Timed-out views are measured on views made to time out, and no sample fails
status: accepted
date: 2026-11-23
deciders: [maintainer]
area: node
kind: code
refines: [D-96, D-102]
supersedes: []
superseded_by: []
enforced_by:
  - node/tests/leader::the_status_names_the_next_views_on_track_proposer
  - scripts/bench.py
---

# D-190: Timed-out views are measured on views made to time out, and no sample fails

## Context and problem

D-96 set the target "with one validator down, timed-out views p99 ≤ 2 s"
before any measurement. Leader reputation (D-102) later made the on-track
leader skip a validator that stopped voting, so killing one validator may
time out no view at all. The baseline of 2026-11-23 had no sample for this
row, and `scripts/bench.py` judged a missing p99 as a pass: the report
claimed a target it had not measured.

## Options considered

1. **Force the timeouts.** `/status` names the next view's on-track
   proposer; the benchmark freezes a validator while the others name it, so
   that view must time out, three times, and a row without samples fails.
2. **Only fail on no samples.** Honest, but the run would fail every time,
   with no way to measure.
3. **Measure the longest commit gap while one validator is down** instead.
   Always has samples, but changes what D-96's target means.

For the stall itself: killing the validator (a restart per attempt), or
freezing it (`SIGSTOP`), which is a crash to its peers and cheap to retry.

## Decision

`/status` gains `next_leader`: the on-track proposer (D-102) of the view
after the current one, computed from a block the node holds for the current
view, or `null` (and on a follower). It is computed once per view, not
on every turn of the node's loop. No rule reads it.

Before its kill-and-restart run, `scripts/bench.py` probes: it polls a
validator that stays up until it names the victim as the next view's
proposer, freezes the victim (`SIGSTOP`) so that view times out, resumes it
(`SIGCONT`) once the others have moved two views on, and lets it catch up.
It repeats until three probes timed out a view (at most 20 attempts; one in
`--smoke`). The timed-out view samples of the probes and of the outage are
judged together against D-96's 2 s. A row with no sample reads "not
measured" and fails.

## Consequences

- Good: the row measures what it names, every run, and cannot pass on
  nothing.
- Good: operators see which validator the next view waits on.
- Bad: the probe adds tens of seconds to a baseline run, and depends on
  polling catching the window in which the next proposer is known but has
  not yet proposed (up to Δ, D-103): about half the attempts catch it on
  the two-core host, and a run that never does fails the row rather than
  passing it.

## Confirmation

`node/tests/leader::the_status_names_the_next_views_on_track_proposer`
checks the named proposer against the proposer of every finalized block
entered on track; `scripts/bench.py` (its `--smoke` run in CI exercises the
probe) and the regenerated `docs/m4-baseline.md`.
