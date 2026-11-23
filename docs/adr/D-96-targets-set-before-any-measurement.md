---
id: D-96
title: Targets, set before any measurement
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: process
kind: intent
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - scripts/bench.py
---

# D-96: Targets, set before any measurement

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E4.6, the baseline. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Targets, set before any measurement: sustained at least 1,000 tx/s with submission-to-receipt p99 at most 2 s; proposal-to-finality p99 at most 1 s (4Δ); with one validator down, timed-out views p99 at most 2 s (2 × base); catch-up of 1,000 blocks within 10 s

## Consequences

Conservative enough to pass on a laptop and catch regressions; tightened once a wide-area setup exists.

## Confirmation

Checked by:

- `scripts/bench.py`
