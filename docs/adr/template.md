---
id: D-NNN
title: One sentence that states the decision
status: proposed
date: YYYY-MM-DD
deciders: [maintainer]
area: consensus
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - crate/tests/file::test_name
---

# D-NNN: One sentence that states the decision

<!--
Copy this file to docs/adr/D-NNN-short-slug.md, taking the next free number
(the highest in docs/decisions.md plus one), and fill in every section
(CONTRIBUTING.md, "Decision records"). The front matter follows the rules of
D-179: keys in this order, one per line, no quotes and no comments; lists
inline ([a, b]) or as indented "- item" lines. Status (D-187): `accepted`
when this pull request implements the decision, `proposed` when it is left
open on purpose. Once merged, only `status`, `superseded_by` and
`enforced_by` may change. Then run scripts/adr/regen.py.
-->

## Context and problem

What forces the decision: the requirement, the constraint, the failure or
measurement that raised it, and links to earlier decisions (D-xx) and docs.

## Options considered

1. **Option A.** What it is, and what it costs.
2. **Option B.** What it is, and what it costs.

## Decision

The chosen option, stated so that a reviewer can tell from code whether a
change follows it.

## Consequences

- Good: what becomes easier or safer.
- Bad: what becomes harder, slower or riskier, and what is given up.

## Confirmation

How the decision is checked: the tests, scripts or TLC configurations named in
`enforced_by`, and what each one shows. A decision of kind `intent` or
`infrastructure` may say `review` and name what a reviewer looks for instead.
