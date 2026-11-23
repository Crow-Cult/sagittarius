---
id: D-09
title: Protocol: HotStuff-2 (ePrint 2023/397), pipelined, with a timeout-certificate pacemaker
status: accepted
date: 2026-10-30
deciders: [maintainer]
area: protocol
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - spec/tla/equal.cfg
  - spec/tla/weighted.cfg
  - spec/tla/heavy.cfg
  - consensus/tests/traces::commits_follow_consecutive_certificates_and_include_ancestors_in_height_order
---

# D-09: Protocol: HotStuff-2 (ePrint 2023/397), pipelined, with a timeout-certificate pacemaker

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-10-30, from M0 and M1. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Protocol: HotStuff-2 (ePrint 2023/397), pipelined, with a timeout-certificate pacemaker

## Consequences

Specified in [protocol](protocol.md). Pipelining, lock-update timing, and the pacemaker substitution are Sagittarius derivations; their safety rules are model-checked (D-26), and liveness is argued on paper.

## Confirmation

Checked by:

- `spec/tla/equal.cfg`
- `spec/tla/weighted.cfg`
- `spec/tla/heavy.cfg`
- `consensus/tests/traces::commits_follow_consecutive_certificates_and_include_ancestors_in_height_order`
