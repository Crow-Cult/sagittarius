---
id: D-01
title: Pure deterministic consensus reducer
status: accepted
date: 2026-10-30
deciders: [maintainer]
area: consensus
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - consensus/tests/reducer::identical_inputs_give_identical_effects
  - consensus/tests/generated::generated_inputs_are_deterministic_and_keep_the_tree_sound
  - scripts/check_core_deps.py
  - crates/consensus/clippy.toml
---

# D-01: Pure deterministic consensus reducer

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-10-30, from the working scope directions. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Pure deterministic consensus reducer

## Consequences

Reproducible simulation; effects handled by runtime.

## Confirmation

Checked by:

- `consensus/tests/reducer::identical_inputs_give_identical_effects`
- `consensus/tests/generated::generated_inputs_are_deterministic_and_keep_the_tree_sound`
- `scripts/check_core_deps.py`
