---
id: D-36
title: Each safety journal record is a full snapshot
status: accepted
date: 2026-11-03
deciders: [maintainer]
area: safety
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - safety/tests/recovery::records_round_trip_through_their_encoding
  - safety/tests/recovery::recovery_rejects_journals_that_lost_or_rewrote_acknowledged_records
  - storage/tests/journal::compaction_keeps_the_last_record_and_its_sequence
---

# D-36: Each safety journal record is a full snapshot

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-03, from E2.2, the safety journal. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Each safety journal record is a full snapshot (`last_voted_view`, `last_proposed_view`, `locked_qc`, halt evidence) plus the exact statement it authorizes, in a versioned canonical encoding. Recovery takes the last record, verifies every certificate again, and rejects decreasing sequences, regressions, foreign statements, and statements not covered by their own record

## Consequences

Recovery does not depend on which appends survived; a lost or rewritten acknowledged record is detected, not trusted. Records carry a full QC (up to about 8 KB with 128 validators).

## Confirmation

Checked by:

- `safety/tests/recovery::records_round_trip_through_their_encoding`
- `safety/tests/recovery::recovery_rejects_journals_that_lost_or_rewrote_acknowledged_records`
- `storage/tests/journal::compaction_keeps_the_last_record_and_its_sequence`
