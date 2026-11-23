---
id: D-58
title: Bounded queues: each receiver keeps a bounded in-flight lane per sender
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: simulator
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - sim/tests/core::a_flood_fills_only_the_flooders_lane
  - sim/tests/mocks::an_overflow_after_gst_is_a_violation
  - sim::queue::tests::rejects_when_full_and_reaps_in_order_within_limits
---

# D-58: Bounded queues: each receiver keeps a bounded in-flight lane per sender

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E3.1 to E3.4. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Bounded queues: each receiver keeps a bounded in-flight lane per sender; overflow drops the newest message and counts it. Transaction queues reject a submit when full; rejections are counted per client and reported. A liveness check after GST requires no honest drops

## Consequences

A flooder fills only its own lane, so honest traffic is never starved; overflow is explicit and reported.

## Confirmation

Checked by:

- `sim/tests/core::a_flood_fills_only_the_flooders_lane`
- `sim/tests/mocks::an_overflow_after_gst_is_a_violation`
- `sim::queue::tests::rejects_when_full_and_reaps_in_order_within_limits`
