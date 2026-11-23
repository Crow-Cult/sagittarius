---
id: D-14
title: View timeout: min(base · 1.5^k, cap) with base 1 s and cap 30 s
status: accepted
date: 2026-10-31
deciders: [maintainer]
area: pacemaker
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - pacemaker::timer::tests::grows_by_one_and_a_half_until_the_cap
  - pacemaker::timer::tests::huge_k_saturates_at_the_cap
  - pacemaker::timer::tests::backoff_exponent_counts_views_since_the_last_certificate
  - pacemaker/tests/timers::timer_grows_by_half_per_failed_view_and_resets_after_a_qc
---

# D-14: View timeout: min(base · 1.5^k, cap) with base 1 s and cap 30 s

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-10-31, from M0 and M1. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

View timeout: `min(base · 1.5^k, cap)` with base 1 s and cap 30 s, `k` = consecutive views since the last observed QC

## Consequences

Integer arithmetic only; observing a QC resets `k`. Values are devnet defaults bound in protocol config; the simulator uses virtual time.

## Confirmation

Checked by:

- `pacemaker::timer::tests::grows_by_one_and_a_half_until_the_cap`
- `pacemaker::timer::tests::huge_k_saturates_at_the_cap`
- `pacemaker::timer::tests::backoff_exponent_counts_views_since_the_last_certificate`
- `pacemaker/tests/timers::timer_grows_by_half_per_failed_view_and_resets_after_a_qc`
