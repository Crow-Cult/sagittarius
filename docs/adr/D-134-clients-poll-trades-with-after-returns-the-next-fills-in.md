---
id: D-134
title: Clients poll: /trades with after returns the next fills in order and a next cursor
status: accepted
date: 2026-11-09
deciders: [maintainer]
area: node
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - orderbook::trades::tests::fills_are_kept_by_market_and_account_with_cursors
  - node/tests/reads::reads_show_the_book_accounts_and_trades
---

# D-134: Clients poll: /trades with after returns the next fills in order and a next cursor

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-09, from E5.5, reads. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Clients poll: `/trades` with `after` returns the next fills in order and a `next` cursor (and `truncated` when the cursor is older than what is kept); `/book` answers with its height. Push streams (SSE or WebSocket) are a later task

## Consequences

No new dependencies or per-client buffers in the node while the read model settles.

## Confirmation

Checked by:

- `orderbook::trades::tests::fills_are_kept_by_market_and_account_with_cursors`
- `node/tests/reads::reads_show_the_book_accounts_and_trades`
