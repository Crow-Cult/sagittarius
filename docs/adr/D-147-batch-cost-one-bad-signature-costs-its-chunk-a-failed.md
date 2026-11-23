---
id: D-147
title: Batch cost: one bad signature costs its chunk a failed equation and a single check of every
status: accepted
date: 2026-11-10
deciders: [maintainer]
area: crypto
kind: code
refines: [D-140]
supersedes: []
superseded_by: []
enforced_by:
  - crypto/tests/zip215::an_all_valid_batch_passes_its_equation_and_one_bad_signature_is_found
---

# D-147: Batch cost: one bad signature costs its chunk a failed equation and a single check of every

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-10, from the E5.6 audit. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-140](D-140-batch-coefficients-128-bit-chunks-of-blake3-output-in-key.md).

## Options considered

Only what the log's own text states:

- 8 µs per signature against about 48, measured) instead of about half.

## Decision

Batch cost (refines D-140): one bad signature costs its chunk a failed equation and a single check of every signature in it, so the worst case, one bad signature in every chunk, costs about 1.5 times single checks (74.8 µs per signature against about 48, measured) instead of about half. Kept: halving failed chunks would save about a tenth, since the equation already costs about 21 µs per signature against 50 for a single check

## Consequences

With D-146, gossip that does this mutes its peer; what remains is a leader putting bad signatures in its own block, which every node must check once anyway, and the local API.

## Confirmation

Checked by:

- `crypto/tests/zip215::an_all_valid_batch_passes_its_equation_and_one_bad_signature_is_found`
