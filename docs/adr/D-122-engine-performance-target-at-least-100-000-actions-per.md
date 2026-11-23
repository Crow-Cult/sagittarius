---
id: D-122
title: Engine performance target: at least 100,000 actions per second on one core in release
status: accepted
date: 2026-11-07
deciders: [maintainer]
area: orderbook
kind: intent
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - orderbook/tests/throughput::at_least_100k_actions_per_second_on_a_10k_book
---

# D-122: Engine performance target: at least 100,000 actions per second on one core in release

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-07, from E5.2, the engine. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Engine performance target: at least 100,000 actions per second on one core in release, on random places, cancels and takers against a book of 10,000 orders

## Consequences

More than ten times the consensus rate, so execution never becomes the bottleneck.

## Confirmation

Checked by:

- `orderbook/tests/throughput::at_least_100k_actions_per_second_on_a_10k_book`
