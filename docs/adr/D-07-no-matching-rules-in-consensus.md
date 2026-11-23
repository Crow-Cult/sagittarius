---
id: D-07
title: No matching rules in consensus
status: accepted
date: 2026-10-30
deciders: [maintainer]
area: consensus
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - scripts/check_adr.py
---

# D-07: No matching rules in consensus

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-10-30, from the working scope directions. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

No matching rules in consensus

## Consequences

Later order-book implementation uses the execution interface.

## Confirmation

Checked by:

- `scripts/check_adr.py` (D-184: consensus may depend only on types, safety and pacemaker)
