---
id: D-133
title: Trade history: the newest 10,000 fills per market and 1,000 per account
status: accepted
date: 2026-11-09
deciders: [maintainer]
area: orderbook
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - orderbook::trades::tests::history_is_bounded_and_a_stale_cursor_is_flagged
  - orderbook::trades::tests::fills_are_kept_by_market_and_account_with_cursors
---

# D-133: Trade history: the newest 10,000 fills per market and 1,000 per account

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-09, from E5.5, reads. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Trade history: the newest 10,000 fills per market and 1,000 per account (as taker or maker), in memory, taken from receipts as blocks execute, including start-up replay (so after a checkpoint restore it covers only the blocks replayed); self-trade cancels are not fills. A fill's cursor is `height.tx_index.action_index.fill_index`, the same on every node

## Consequences

Recent market data at no storage cost; complete history is an external indexer's job, which replays finalized blocks.

## Confirmation

Checked by:

- `orderbook::trades::tests::history_is_bounded_and_a_stale_cursor_is_flagged`
- `orderbook::trades::tests::fills_are_kept_by_market_and_account_with_cursors`
