---
id: D-138
title: Block timestamps: the header carries the proposer's time in milliseconds
status: accepted
date: 2026-11-09
deciders: [maintainer]
area: protocol
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - consensus/tests/timestamps::a_block_too_far_ahead_is_kept_but_not_voted_for
  - consensus/tests/timestamps::block_rules_check_timestamp_presence_and_order
  - sim/tests/catalog::clocks_within_the_bound_refuse_nothing
---

# D-138: Block timestamps: the header carries the proposer's time in milliseconds

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-09, from the open choices. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Block timestamps (resolves the timestamp deferral in "Changes from the supplied brief"): the header carries the proposer's time in milliseconds; it must exceed the parent's, and a validator refuses to vote for a block more than `MAX_CLOCK_AHEAD` (a protocol constant, 500 ms initially) ahead of its own clock. Clock readings enter the reducer as events, so it stays pure. It lands with M6's header change

## Consequences

Perpetual funding, order expiry and client-facing times need agreed time. One bounded proposer is enough at this scale; a stake-weighted median would grow every vote and certificate.

## Confirmation

Checked by:

- `consensus/tests/timestamps::a_block_too_far_ahead_is_kept_but_not_voted_for`
- `consensus/tests/timestamps::block_rules_check_timestamp_presence_and_order`
- `sim/tests/catalog::clocks_within_the_bound_refuse_nothing`
