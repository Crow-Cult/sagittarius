---
id: D-94
title: Baseline conditions: four equal validators as separate release-build processes on one host
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: node
kind: intent
refines: [D-20]
supersedes: []
superseded_by: []
enforced_by:
  - scripts/bench.py
---

# D-94: Baseline conditions: four equal validators as separate release-build processes on one host

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E4.6, the baseline. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-20](D-20-performance-targets-are-set-at-m4-once-workload-and-hardware.md).

## Options considered

Not recorded when decided.

## Decision

Baseline conditions (D-20): four equal validators as separate release-build processes on one host over loopback, with the default genesis timing (Δ 250 ms, base 1 s) and limits. The report records CPU, cores, memory, operating system, `rustc`, and the git commit

## Consequences

Repeatable on any developer machine; it measures the software, and says so, not a wide-area network.

## Confirmation

Checked by:

- `scripts/bench.py`
