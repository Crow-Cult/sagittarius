---
id: D-05
title: Committed-only toy execution, no header state root initially
status: accepted
date: 2026-10-30
deciders: [maintainer]
area: execution
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - testkit/tests/mocks::executor_applies_in_order_and_replays_idempotently
  - execution/tests/executor::the_cursor_replays_idempotently_and_refuses_conflicts_and_gaps
---

# D-05: Committed-only toy execution, no header state root initially

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-10-30, from the working scope directions. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Committed-only toy execution, no header state root initially

## Consequences

Clear integration contract; certified application state deferred.

## Confirmation

Checked by:

- `testkit/tests/mocks::executor_applies_in_order_and_replays_idempotently`
- `execution/tests/executor::the_cursor_replays_idempotently_and_refuses_conflicts_and_gaps`
