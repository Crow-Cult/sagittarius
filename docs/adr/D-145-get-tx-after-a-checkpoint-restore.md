---
id: D-145
title: GET /tx after a checkpoint restore
status: accepted
date: 2026-11-10
deciders: [maintainer]
area: node
kind: code
refines: [D-88, D-133]
supersedes: []
superseded_by: []
enforced_by:
  - scripts/devnet.py
---

# D-145: GET /tx after a checkpoint restore

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-10, from the E5.6 findings. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-88](D-88-submission-endpoint-http-with-json-axum-bound-to-localhost.md), [D-133](D-133-trade-history-the-newest-10-000-fills-per-market-and-1-000.md).

## Options considered

Not recorded when decided.

## Decision

`GET /tx` after a checkpoint restore (E5.6 finding 2; refines D-88 as D-133 does for trades): the index holds only the blocks replayed or executed since the restore, so on that node a transaction committed at or below the checkpoint answers `unknown`. The devnet checks a restarted node only for transactions above its checkpoint, and every transaction on the survivors

## Consequences

Receipts are not stored, and rebuilding them would mean executing below the checkpoint, which the checkpoint exists to avoid; complete history is an indexer's job (D-133). The devnet had failed whenever the chain passed a checkpoint between its transactions and the kill (reproduced by holding the run at heights 960 and 1,010).

## Confirmation

Checked by:

- `scripts/devnet.py`
