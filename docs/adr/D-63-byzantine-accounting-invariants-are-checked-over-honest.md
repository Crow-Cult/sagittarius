---
id: D-63
title: Byzantine accounting: invariants are checked over honest nodes only
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: simulator
kind: code
refines: [D-49]
supersedes: []
superseded_by: []
enforced_by:
  - sim/tests/byzantine::forged_votes_never_count
  - sim/tests/byzantine::everything_at_once_with_clients_and_a_lossy_start
---

# D-63: Byzantine accounting: invariants are checked over honest nodes only

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E3.1 to E3.4. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-49](D-49-byzantine-validators-equivocation-by-twins-two-honest.md).

## Options considered

Not recorded when decided.

## Decision

Byzantine accounting (refines D-49): invariants are checked over honest nodes only; a Byzantine validator's conflicting signatures are reported as evidence, not failures. Two honest-side checks are added: no honest node halts, and every honest signature in a committed QC is one that validator produced, re-verified with Ed25519 independently of the reducer. With Twins, a message addressed to a validator goes to every node holding its key

## Consequences

Faulty nodes can do anything without false alarms, and a forged attribution is caught even if the reducer's verification regresses.

## Confirmation

Checked by:

- `sim/tests/byzantine::forged_votes_never_count`
- `sim/tests/byzantine::everything_at_once_with_clients_and_a_lossy_start`
