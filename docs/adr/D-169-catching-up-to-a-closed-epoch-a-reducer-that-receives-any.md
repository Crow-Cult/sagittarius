---
id: D-169
title: Catching up to a closed epoch: a reducer that receives any message of a later epoch
status: accepted
date: 2026-11-14
deciders: [maintainer]
area: consensus
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - sim/tests/catalog::the_scenario_matrix_passes_and_renders_the_report
  - sim/tests/epochs::each_epoch_starts_on_the_closing_block_and_suffix_blocks_stay_out
---

# D-169: Catching up to a closed epoch: a reducer that receives any message of a later epoch

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-14, from E6.4, the handoff. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Only what the log's own text states:

- A broadcast of the closing certificate was tried as well and dropped: no scenario needed it once this rule was in.

## Decision

Catching up to a closed epoch (E6.4, found by the simulator): a reducer that receives any message of a later epoch range-syncs up to its boundary without waiting for half a sync window, one fetch in flight and a retry, at another peer, on each such message; the runtime passes those messages to it as well as buffering them

## Consequences

Validators that closed stop sending epoch e messages, so one that missed the closing commit could otherwise wait below the boundary for ever; the next epoch's traffic is the signal that the closing block is final somewhere. A broadcast of the closing certificate was tried as well and dropped: no scenario needed it once this rule was in. A validator that leaves the set hears no next-epoch messages; D-172 adds the reply that wakes it.

## Confirmation

Checked by:

- `sim/tests/catalog::the_scenario_matrix_passes_and_renders_the_report`
- `sim/tests/epochs::each_epoch_starts_on_the_closing_block_and_suffix_blocks_stay_out`
