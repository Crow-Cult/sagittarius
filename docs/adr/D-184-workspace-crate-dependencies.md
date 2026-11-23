---
id: D-184
title: Workspace crates depend only along allowed edges, each tied to a decision
status: accepted
date: 2026-11-23
deciders: [maintainer]
area: tooling
kind: code
refines: [D-07, D-27, D-82]
supersedes: []
superseded_by: []
enforced_by:
  - scripts/check_adr.py
---

# D-184: Workspace crates depend only along allowed edges, each tied to a decision

## Context and problem

Which crate may use which is a set of decisions (D-07: no matching rules in
consensus; D-27: the traits live in `sagittarius-types`; D-32, D-89, D-119:
core crates; D-82: the node runs the reducer), but nothing checked the graph:
D-07 was the one code-visible decision enforced by review alone after the
migration (E7.2). D-179 requires an ADR for crate boundaries.

## Options considered

1. **A table of allowed edges, each citing the decisions behind it**,
   seeded from today's graph; any other edge fails.
2. **Layer numbers**, allowing any edge downwards: shorter, but an edge no
   decision allows (consensus using execution) would pass.
3. **A frozen snapshot of the graph** without reasons: every legitimate
   change is an unexplained diff.

## Decision

`scripts/check_adr.py` holds the allowed edges between workspace crates, each
citing the decisions that allow it, and fails on a normal or build dependency
of one workspace crate on another that is not in the table, on an edge in the
table that no crate uses any more, and on a citation that is not an accepted
or proposed ADR. Dev-dependencies (tests) are not checked. Adding an edge
means adding it to the table with its decision, in the same pull request as
the ADR that decides it when none exists. The graph when this was decided:

| Crate | May depend on |
| --- | --- |
| types | (nothing in the workspace) |
| crypto, safety, pacemaker, execution, mempool, storage | types |
| consensus | types, safety, pacemaker |
| orderbook | types, execution |
| network | types, crypto |
| config | types, crypto, execution, orderbook |
| testkit | types, crypto, config |
| sim | types, crypto, safety, pacemaker, consensus, execution, orderbook, config, testkit |
| node | types, crypto, safety, pacemaker, consensus, execution, orderbook, mempool, network, storage, config |

## Consequences

- Good: D-07 and the other boundary decisions are checked on every change;
  a new dependency between crates is always a reviewed decision.
- Bad: one more table to keep up to date; a crate split or merge changes it.

## Confirmation

`scripts/check_adr.py` (its `--self-test` adds a forbidden edge and expects
the failure).
