---
id: D-128
title: Certified heights: every height divisible by 10 (CERTIFY_EVERY, a protocol constant)
status: accepted
date: 2026-11-07
deciders: [maintainer]
area: protocol
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - types::state_cert::tests::only_certified_heights_and_the_state_domain_count
---

# D-128: Certified heights: every height divisible by 10 (CERTIFY_EVERY, a protocol constant)

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-07, from E5.4, state certificates. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Certified heights: every height divisible by 10 (`CERTIFY_EVERY`, a protocol constant); checkpoint intervals must be multiples of it, so every checkpoint is certified

## Consequences

About ten certificates a second at the devnet's rate, one signature per validator per ten blocks.

## Confirmation

Checked by:

- `types::state_cert::tests::only_certified_heights_and_the_state_domain_count`
