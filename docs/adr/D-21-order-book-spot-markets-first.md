---
id: D-21
title: Order book: spot markets first
status: accepted
date: 2026-10-31
deciders: [maintainer]
area: orderbook
kind: intent
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - review
---

# D-21: Order book: spot markets first

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-10-31, from M0 and M1. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Order book: spot markets first; perpetuals later

## Consequences

First order-book version needs no margin, funding, liquidation, or price oracle.

## Confirmation

Review: no test, script or model checks this decision yet; a reviewer checks changes against the Decision above.
