---
id: D-132
title: Read endpoints on the HTTP API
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

# D-132: Read endpoints on the HTTP API

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-09, from E5.5, reads. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Read endpoints on the HTTP API: `GET /markets`, `/book/{market}?depth=N`, `/order/{height}/{tx}/{action}`, `/account/{id}` (balances, nonce, open orders), `/account/{id}/orders?after=&limit=`, `/account/{id}/trades?limit=`, `/trades/{market}?after=&limit=`; on a key-value chain they answer 404. The engine keeps an index of resting orders by owner (not part of the state root)

## Consequences

Covers a trading client and a market-data reader without receipts; the owner index makes an account's orders a range read.

## Confirmation

Checked by:

- `node/tests/reads::reads_show_the_book_accounts_and_trades`
