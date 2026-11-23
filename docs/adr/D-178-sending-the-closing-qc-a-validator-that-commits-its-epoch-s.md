---
id: D-178
title: Sending the closing QC: a validator that commits its epoch's closing block first broadcasts
status: accepted
date: 2026-11-23
deciders: [maintainer]
area: consensus
kind: code
refines: [D-151, D-169]
supersedes: []
superseded_by: []
enforced_by:
  - sim/tests/epochs::the_closing_qc_reaches_every_validator_without_a_timeout_or_a_sync
---

# D-178: Sending the closing QC: a validator that commits its epoch's closing block first broadcasts

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-23, from the E6.5 follow-up fixes. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-151](D-151-boundary-rules-b1-blocks-above-the-boundary-carry-empty.md), [D-169](D-169-catching-up-to-a-closed-epoch-a-reducer-that-receives-any.md).

## Options considered

Not recorded when decided.

## Decision

Sending the closing QC (E6.5 follow-up; refines D-151 B2, D-169): a validator that commits its epoch's closing block first broadcasts the QC that committed it, once, in a `NewView` to that epoch's validators, then stops acting in the epoch

## Consequences

The QC's collector was the only node that knew of the close; the others waited for a view timeout or a range sync, about 1 to 1.7 s per boundary under load in the baseline. With the broadcast, boundary gaps are at most about 0.2 s; D-169 still covers those that miss it.

## Confirmation

Checked by:

- `sim/tests/epochs::the_closing_qc_reaches_every_validator_without_a_timeout_or_a_sync`
