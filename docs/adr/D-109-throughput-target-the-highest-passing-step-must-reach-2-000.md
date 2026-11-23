---
id: D-109
title: Throughput target: the highest passing step must reach 2,000 tx/s per host core
status: accepted
date: 2026-11-05
deciders: [maintainer]
area: process
kind: intent
refines: [D-96]
supersedes: []
superseded_by: []
enforced_by:
  - scripts/bench.py
---

# D-109: Throughput target: the highest passing step must reach 2,000 tx/s per host core

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-05, from E4.9, throughput. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-96](D-96-targets-set-before-any-measurement.md).

## Options considered

Not recorded when decided.

## Decision

Throughput target (refines D-96): the highest passing step must reach 2,000 tx/s per host core, up to 8,000 tx/s; an overloaded step's finality is reported but not judged

## Consequences

One Ed25519 check per transaction per validator is unavoidable: at 8,000 tx/s with four validators that is about 1.6 cores alone, more than a 2-core host has with networking, hashing, storage and the generator. The 8,000 tx/s step is judged on a host with at least 8 cores (2 per validator); the 2-core container is the floor (4,000 tx/s).

## Confirmation

Checked by:

- `scripts/bench.py`
