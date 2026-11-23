---
id: D-32
title: The pacemaker is its own crate depending only on types
status: accepted
date: 2026-11-02
deciders: [maintainer]
area: pacemaker
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - scripts/check_core_deps.py
  - pacemaker/tests/determinism::generated_inputs_are_deterministic_and_keep_the_invariants
  - pacemaker/tests/view_change::view_entry_actions_come_in_protocol_order
  - scripts/check_adr.py
---

# D-32: The pacemaker is its own crate depending only on types

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-02, from E2.1, the pacemaker. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Only what the log's own text states:

- Exhausting `u64` IDs stops the pacemaker rather than reusing one The architecture's dependency rule holds (crypto stays out).

## Decision

The pacemaker is its own crate depending only on `types`. It takes `Verified*` evidence, returns `Action`s, gets `leader(view)` through an injected `LeaderSchedule`, and allocates every `TimerId`; each armed timer gets a fresh ID, which is the timer generation. Exhausting `u64` IDs stops the pacemaker rather than reusing one

## Consequences

The architecture's dependency rule holds (crypto stays out). Consensus must route all timer expiries to the pacemaker.

## Confirmation

Checked by:

- `scripts/check_core_deps.py`
- `pacemaker/tests/determinism::generated_inputs_are_deterministic_and_keep_the_invariants`
- `pacemaker/tests/view_change::view_entry_actions_come_in_protocol_order`
