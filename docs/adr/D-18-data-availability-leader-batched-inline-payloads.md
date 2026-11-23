---
id: D-18
title: Data availability: leader-batched inline payloads
status: accepted
date: 2026-10-31
deciders: [maintainer]
area: protocol
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - types::block::tests::rejects_each_validity_rule
  - types::payload::tests::validation_enforces_each_limit_at_the_boundary
---

# D-18: Data availability: leader-batched inline payloads

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-10-31, from M0 and M1. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Data availability: leader-batched inline payloads; vote only with the full payload

## Consequences

Confirms D-03. A DAG or digest mode is a later protocol version.

## Confirmation

Checked by:

- `types::block::tests::rejects_each_validity_rule`
- `types::payload::tests::validation_enforces_each_limit_at_the_boundary`
