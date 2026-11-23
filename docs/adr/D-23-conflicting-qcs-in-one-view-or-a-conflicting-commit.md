---
id: D-23
title: Conflicting QCs in one view, or a conflicting commit
status: accepted
date: 2026-10-31
deciders: [maintainer]
area: safety
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - consensus/tests/reducer::conflicting_certificates_halt_the_node_but_sync_is_still_answered
  - consensus/tests/reducer::a_halt_survives_a_restart_and_a_halted_leader_never_proposes
  - safety/tests/recovery::halt_and_its_evidence_survive_restart
  - node/tests/halt::a_node_restarted_with_a_halt_in_its_journal_stays_halted
---

# D-23: Conflicting QCs in one view, or a conflicting commit

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-10-31, from M0 and M1. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Conflicting QCs in one view, or a conflicting commit: record evidence, persist a `halted` flag, stop voting and proposing

## Consequences

Keeps committed history and sync serving; restart requires operator action.

## Confirmation

Checked by:

- `consensus/tests/reducer::conflicting_certificates_halt_the_node_but_sync_is_still_answered`
- `consensus/tests/reducer::a_halt_survives_a_restart_and_a_halted_leader_never_proposes`
- `safety/tests/recovery::halt_and_its_evidence_survive_restart`
- `node/tests/halt::a_node_restarted_with_a_halt_in_its_journal_stays_halted`
