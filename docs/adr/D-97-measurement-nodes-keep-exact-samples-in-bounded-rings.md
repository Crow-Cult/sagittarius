---
id: D-97
title: Measurement: nodes keep exact samples in bounded rings
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: node
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - node::samples::tests::samples_pair_starts_with_ends_and_count_only_timed_out_views
  - node/tests/mempool::the_load_generator_feeds_batches_and_nodes_record_samples
---

# D-97: Measurement: nodes keep exact samples in bounded rings

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E4.6, the baseline. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Measurement: nodes keep exact samples in bounded rings, served at `GET /samples`: proposal-to-finality on the proposer, admission-to-commit for transactions submitted to that node, and the duration of views that ended in a timeout. The load generator and `scripts/bench.py` measure throughput and catch-up from outside. The script writes `docs/m4-baseline.md` with the conditions, exact p50, p95, and p99, and pass or fail per target; CI runs a 10-second smoke version without targets

## Consequences

Exact percentiles without polling distortion; the report is a dated snapshot, and the harness itself stays working.

## Confirmation

Checked by:

- `node::samples::tests::samples_pair_starts_with_ends_and_count_only_timed_out_views`
- `node/tests/mempool::the_load_generator_feeds_batches_and_nodes_record_samples`
