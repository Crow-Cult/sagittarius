---
id: D-131
title: Reads go through the node's event loop, which answers from the executor's live state
status: accepted
date: 2026-11-09
deciders: [maintainer]
area: node
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - node/tests/reads::reads_show_the_book_accounts_and_trades
---

# D-131: Reads go through the node's event loop, which answers from the executor's live state

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-09, from E5.5, reads. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Reads go through the node's event loop, which answers from the executor's live state; every answer carries the executed height, its state root and the highest certified height; answers are bounded (book depth at most 1,000 levels, pages at most 1,000 items)

## Consequences

One owner for the state and no copies; a read costs microseconds, so it cannot stall consensus, and a client can match what it read with a state certificate.

## Confirmation

Checked by:

- `node/tests/reads::reads_show_the_book_accounts_and_trades`
