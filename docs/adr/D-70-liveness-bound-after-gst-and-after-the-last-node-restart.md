---
id: D-70
title: Liveness bound: after GST, and after the last node restart
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: simulator
kind: code
refines: [D-50]
supersedes: []
superseded_by: []
enforced_by:
  - sim::scenarios::liveness::tests::the_bound_scales_with_the_timer_cap
  - sim::scenarios::liveness::tests::k_matches_the_closed_cases_and_grows_as_honesty_falls
  - sim/tests/catalog::a_missed_liveness_bound_is_reported
---

# D-70: Liveness bound: after GST, and after the last node restart

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E3.5. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-50](D-50-network-and-liveness-before-gst-arbitrary-loss-delay.md).

## Options considered

Only what the log's own text states:

- `K` is the number of views until the chance of no three consecutive honest leaders falls below 10⁻⁹, from the stake that is honest and up The check follows the protocol's argument (one view for timers to converge, then `K` worst-case views) rather than a tuned deadline;

## Decision

Liveness bound (refines D-50): after GST, and after the last node restart, every honest node that is up commits within `(1 + K) · (cap + 2Δ)`. `K` is the number of views until the chance of no three consecutive honest leaders falls below 10⁻⁹, from the stake that is honest and up

## Consequences

The check follows the protocol's argument (one view for timers to converge, then `K` worst-case views) rather than a tuned deadline; each scenario reports the bound and the measured time.

## Confirmation

Checked by:

- `sim::scenarios::liveness::tests::the_bound_scales_with_the_timer_cap`
- `sim::scenarios::liveness::tests::k_matches_the_closed_cases_and_grows_as_honesty_falls`
- `sim/tests/catalog::a_missed_liveness_bound_is_reported`
