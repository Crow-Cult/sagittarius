---
id: D-77
title: Delivery: ordered TCP sessions
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: network
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - network/tests/transport::queues_outlive_sessions_and_overflow_is_counted
  - network/tests/transport::a_full_lane_pauses_only_its_peer
  - network/tests/transport::both_dialing_keep_the_lower_ids_session
---

# D-77: Delivery: ordered TCP sessions

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E4.1, the transport. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Delivery: ordered TCP sessions; the lower validator ID dials. Each peer has a bounded outbound queue that survives reconnects (tail drop, counted, as D-58) and a bounded inbound lane (a full lane pauses that peer's reader, so TCP pushes back on it alone); dials retry with capped exponential backoff and jitter. Messages in flight on a dying socket are lost; timeouts, D-69, and range sync recover. No acknowledgments

## Consequences

Matches the simulator's delivery model: loss before GST, prompt delivery after; a slow or flooding peer cannot starve the others.

## Confirmation

Checked by:

- `network/tests/transport::queues_outlive_sessions_and_overflow_is_counted`
- `network/tests/transport::a_full_lane_pauses_only_its_peer`
- `network/tests/transport::both_dialing_keep_the_lower_ids_session`
