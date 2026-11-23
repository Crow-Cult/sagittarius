---
id: D-155
title: Timestamp rules: timestamp is Unix milliseconds, 0 for genesis
status: accepted
date: 2026-11-13
deciders: [maintainer]
area: protocol
kind: code
refines: [D-138]
supersedes: []
superseded_by: []
enforced_by:
  - consensus/tests/timestamps::block_rules_check_timestamp_presence_and_order
  - consensus/tests/timestamps::the_proposer_uses_its_clock_and_stays_above_the_parent
---

# D-155: Timestamp rules: timestamp is Unix milliseconds, 0 for genesis

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-13, from E6.2, version 2. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-138](D-138-block-timestamps-the-header-carries-the-proposer-s-time-in.md).

## Options considered

Not recorded when decided.

## Decision

Timestamp rules (E6.2; refines D-138): `timestamp` is Unix milliseconds, 0 for genesis; above the parent's is block validity, checked by every node including sync (the first block of an anchored range is vouched for by the quorum behind the anchor); at most `MAX_CLOCK_AHEAD` (500 ms) ahead of the node's clock is a vote rule only: such a block stays in the tree, is not voted for, and is counted; the proposer stamps the later of its clock and the parent's time plus 1 ms

## Consequences

Validity must not depend on a local clock, or nodes would disagree about which blocks exist; refusing only the vote bounds one proposer's push forward while a quorum of other clocks can still certify the block.

## Confirmation

Checked by:

- `consensus/tests/timestamps::block_rules_check_timestamp_presence_and_order`
- `consensus/tests/timestamps::the_proposer_uses_its_clock_and_stays_above_the_parent`
