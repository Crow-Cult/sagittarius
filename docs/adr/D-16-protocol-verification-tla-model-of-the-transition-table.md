---
id: D-16
title: Protocol verification: TLA+ model of the transition table, model-checked for safety
status: accepted
date: 2026-10-31
deciders: [maintainer]
area: protocol
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - spec/tla/equal.cfg
  - spec/tla/nolock.cfg
  - sim/tests/byzantine::twins_equivocate_and_honest_nodes_stay_safe_and_live
---

# D-16: Protocol verification: TLA+ model of the transition table, model-checked for safety

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-10-31, from M0 and M1. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Protocol verification: TLA+ model of the transition table, model-checked for safety, plus Twins-style simulator scenarios

## Consequences

The TLC safety check closes M0 (D-26); simulator scenarios are M3 exit evidence. The TLA+ model lives in `spec/tla/`.

## Confirmation

Checked by:

- `spec/tla/equal.cfg`
- `spec/tla/nolock.cfg`
- `sim/tests/byzantine::twins_equivocate_and_honest_nodes_stay_safe_and_live`
