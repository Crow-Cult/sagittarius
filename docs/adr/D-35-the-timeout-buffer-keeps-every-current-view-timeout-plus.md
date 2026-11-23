---
id: D-35
title: The timeout buffer keeps every current-view timeout plus each sender's single highest
status: accepted
date: 2026-11-02
deciders: [maintainer]
area: pacemaker
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - pacemaker/tests/timeouts::a_sender_flooding_future_views_holds_one_buffer_slot
  - pacemaker/tests/timeouts::current_view_timeouts_survive_a_senders_future_timeout
  - pacemaker/tests/timeouts::timeouts_below_the_current_view_are_ignored
---

# D-35: The timeout buffer keeps every current-view timeout plus each sender's single highest

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-02, from E2.1, the pacemaker. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Only what the log's own text states:

- Honest views only rise, so no honest timeout that still matters is dropped.

## Decision

The timeout buffer keeps every current-view timeout plus each sender's single highest future-view timeout. The node's own signed timeout is looped back as input. A TC is assembled from verified timeouts by `CertVerifier::assemble_tc` without re-verifying signatures

## Consequences

Memory is at most two entries per validator. Honest views only rise, so no honest timeout that still matters is dropped.

## Confirmation

Checked by:

- `pacemaker/tests/timeouts::a_sender_flooding_future_views_holds_one_buffer_slot`
- `pacemaker/tests/timeouts::current_view_timeouts_survive_a_senders_future_timeout`
- `pacemaker/tests/timeouts::timeouts_below_the_current_view_are_ignored`
