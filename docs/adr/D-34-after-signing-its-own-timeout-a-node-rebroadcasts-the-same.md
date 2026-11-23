---
id: D-34
title: After signing its own timeout, a node rebroadcasts the same signed timeout every d_k of
status: accepted
date: 2026-11-02
deciders: [maintainer]
area: pacemaker
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - pacemaker/tests/timers::own_timeout_is_retransmitted_every_view_timer_until_the_view_ends
  - pacemaker/tests/timeouts::joined_future_view_retransmits_once_entered
---

# D-34: After signing its own timeout, a node rebroadcasts the same signed timeout every d_k of

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-02, from E2.1, the pacemaker. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

After signing its own timeout, a node rebroadcasts the same signed timeout every `d_k` of the current view until it leaves the view

## Consequences

Bounded traffic that grows with backoff; recovers timeouts lost before GST. No new signature per retransmission.

## Confirmation

Checked by:

- `pacemaker/tests/timers::own_timeout_is_retransmitted_every_view_timer_until_the_view_ends`
- `pacemaker/tests/timeouts::joined_future_view_retransmits_once_entered`
