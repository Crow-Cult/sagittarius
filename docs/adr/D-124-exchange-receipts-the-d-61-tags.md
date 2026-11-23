---
id: D-124
title: Exchange receipts: the D-61 tags
status: accepted
date: 2026-11-07
deciders: [maintainer]
area: orderbook
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - orderbook/tests/executor::admission_follows_d61_and_applied_receipts_carry_every_action
  - orderbook/tests/vectors::orderbook_vectors_match_the_independent_generator
---

# D-124: Exchange receipts: the D-61 tags

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-07, from E5.3, integration. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Exchange receipts: the D-61 tags (`0x00` applied, `0x01` stale, `0x02` gapped, `0x03` bad signature, `0x04` malformed); applied carries the per-action results (`Vec<ActionResult>`). `GET /tx/{id}` decodes them to JSON beside the hex bytes; book and balance reads stay in E5.5

## Consequences

A client learns its order IDs, fills, fees and rejection reasons from its own receipt.

## Confirmation

Checked by:

- `orderbook/tests/executor::admission_follows_d61_and_applied_receipts_carry_every_action`
- `orderbook/tests/vectors::orderbook_vectors_match_the_independent_generator`
