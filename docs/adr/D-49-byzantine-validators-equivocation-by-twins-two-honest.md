---
id: D-49
title: Byzantine validators: equivocation by Twins (two honest reducers sharing one key)
status: accepted
date: 2026-11-03
deciders: [maintainer]
area: simulator
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - sim/tests/byzantine::twins_equivocate_and_honest_nodes_stay_safe_and_live
  - sim/tests/byzantine::withheld_votes_and_split_proposals_cost_time_not_safety
  - sim/tests/byzantine::a_late_qc_reveal_is_absorbed
  - sim/tests/byzantine::replayed_messages_change_nothing
  - sim/tests/byzantine::corrupted_messages_are_rejected
---

# D-49: Byzantine validators: equivocation by Twins (two honest reducers sharing one key)

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-03, from M3, the simulator. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Only what the log's own text states:

- A Byzantine node signs only with its own key Faults are real protocol code plus targeted deviations, as in the Twins method, rather than bespoke scripts;

## Decision

Byzantine validators: equivocation by Twins (two honest reducers sharing one key); withholding, delay, late QC reveal, replay, and malformed data by programmable filters on a real reducer's outgoing effects. A Byzantine node signs only with its own key

## Consequences

Faults are real protocol code plus targeted deviations, as in the Twins method, rather than bespoke scripts; forgery of honest signatures is impossible by construction.

## Confirmation

Checked by:

- `sim/tests/byzantine::twins_equivocate_and_honest_nodes_stay_safe_and_live`
- `sim/tests/byzantine::withheld_votes_and_split_proposals_cost_time_not_safety`
- `sim/tests/byzantine::a_late_qc_reveal_is_absorbed`
- `sim/tests/byzantine::replayed_messages_change_nothing`
- `sim/tests/byzantine::corrupted_messages_are_rejected`
