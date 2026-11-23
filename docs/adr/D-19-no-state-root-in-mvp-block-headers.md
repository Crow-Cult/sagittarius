---
id: D-19
title: No state root in MVP block headers
status: superseded
date: 2026-10-31
deciders: [maintainer]
area: protocol
kind: code
refines: []
supersedes: []
superseded_by: [D-127]
enforced_by:
  - review
---

# D-19: No state root in MVP block headers

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-10-31, from M0 and M1. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It is superseded by [D-127](D-127-state-certificates-after-executing-a-certified-height-each.md).

## Options considered

Not recorded when decided.

## Decision

No state root in MVP block headers

## Consequences

Confirms D-05. Choose pre-execution or lagged root before the order book exposes state proofs.

## Confirmation

Review: no test, script or model checks this decision yet; a reviewer checks changes against the Decision above.
