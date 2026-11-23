---
id: D-81
title: Crash testing: the test binary runs a node-like storage workload
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: storage
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - storage/tests/crash::kills_at_every_crash_point_lose_no_vote_and_allow_no_conflict
  - storage/tests/store::power_cuts_keep_acknowledged_finality
  - storage/tests/epochs::kills_around_the_handoff_lose_nothing
---

# D-81: Crash testing: the test binary runs a node-like storage workload

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E4.2, storage. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Crash testing: the test binary runs a node-like storage workload (real safety rules, journal, and store) in a child process and calls `abort()` at named crash points (before and after each write, after each sync, during rename and compaction); the parent reopens the directory and checks that no acknowledged record is lost, recovery accepts the result, and finality is all or none, and the restarted node refuses a conflicting vote in every view it voted in. Crash points and faulty disks are behind a test-only `faults` feature. Separately, an in-process faulty disk under the journal's file trait and `redb`'s `StorageBackend` drops writes not yet synced, tears the last write, flips bits, and fails syncs

## Consequences

Real process termination for the M4 exit gate, plus the power-loss and bad-disk cases a kill cannot produce, deterministically from a seed.

## Confirmation

Checked by:

- `storage/tests/crash::kills_at_every_crash_point_lose_no_vote_and_allow_no_conflict`
- `storage/tests/store::power_cuts_keep_acknowledged_finality`
- `storage/tests/epochs::kills_around_the_handoff_lose_nothing`
