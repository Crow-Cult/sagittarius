---
id: D-164
title: Snapshots with the system section
status: accepted
date: 2026-11-13
deciders: [maintainer]
area: execution
kind: code
refines: [D-100]
supersedes: []
superseded_by: []
enforced_by:
  - testkit/tests/epochs::snapshots_carry_the_system_section
---

# D-164: Snapshots with the system section

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-13, from E6.3, set changes in execution. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-100](D-100-executor-checkpoints-every-1-000-finalized-blocks-the-node.md).

## Options considered

Not recorded when decided.

## Decision

Snapshots with the system section (E6.3; refines D-100): on version 2 chains the toy executor's snapshot is format 3 and the exchange's format 4, each its earlier contents followed by `epoch u64 ‖ current validators ‖ pending Option<validators>`; versions 0 and 1 keep formats 1 and 2; a restore refuses another format or a system epoch that is not the snapshot height's

## Consequences

One blob per checkpoint, so the checkpoint record and checkpoint sync are unchanged, and the format names the chain version it belongs to.

## Confirmation

Checked by:

- `testkit/tests/epochs::snapshots_carry_the_system_section`
