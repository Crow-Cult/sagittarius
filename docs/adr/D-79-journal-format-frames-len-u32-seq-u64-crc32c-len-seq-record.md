---
id: D-79
title: Journal format: frames len u32 ‖ seq u64 ‖ crc32c(len ‖ seq) ‖ record ‖ crc32c(all before)
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: storage
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - storage::journal::tests::frame_layout
  - storage/tests/journal::power_cuts_never_lose_an_acknowledged_record
  - storage/tests/journal::flipped_bits_never_yield_other_records
  - storage/tests/journal::a_failed_sync_or_write_stops_the_journal
---

# D-79: Journal format: frames len u32 ‖ seq u64 ‖ crc32c(len ‖ seq) ‖ record ‖ crc32c(all before)

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E4.2, storage. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Journal format: frames `len u32 ‖ seq u64 ‖ crc32c(len ‖ seq) ‖ record ‖ crc32c(all before)`, big-endian like the codec; the header checksum makes a frame's length trustworthy, so a bad frame followed by a good one is corruption, not a torn tail; `fdatasync` after every append, and the directory is synced when a file is created or renamed. On open, a short or bad last frame is cut off (it was never acknowledged); a bad frame anywhere else refuses to start. Any write or sync error is final: the journal refuses further appends, so signing stops (D-37). Above 64 MiB the journal is compacted: the last record is written to a new file, synced, and renamed over the old one

## Consequences

A torn tail from a crash is normal and recoverable; corruption of acknowledged history is never silently skipped; a failed `fsync` is never retried into a false acknowledgment; every signed statement stays on record between compactions.

## Confirmation

Checked by:

- `storage::journal::tests::frame_layout`
- `storage/tests/journal::power_cuts_never_lose_an_acknowledged_record`
- `storage/tests/journal::flipped_bits_never_yield_other_records`
- `storage/tests/journal::a_failed_sync_or_write_stops_the_journal`
