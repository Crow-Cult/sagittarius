---
id: D-93
title: Devnet: scripts/devnet.py (Python standard library) builds the binary
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: node
kind: infrastructure
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - scripts/devnet.py
---

# D-93: Devnet: scripts/devnet.py (Python standard library) builds the binary

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E4.5, the node binary and operations. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Devnet: `scripts/devnet.py` (Python standard library) builds the binary, generates keys and a genesis, writes four configurations, starts four processes, submits transactions over HTTP, kills one validator with SIGKILL, restarts it, and checks that it catches up and that every node reports the same finalized block at a common height. CI runs it as a smoke test; it can also keep the devnet running for manual use

## Consequences

The M4 "four independently running validators with a failed and restarted node" is demonstrated on every change, with real processes.

## Confirmation

Checked by:

- `scripts/devnet.py`
