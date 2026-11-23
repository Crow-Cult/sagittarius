---
id: D-62
title: Clients: each client sends to a home node, so its transactions queue in order
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: simulator
kind: code
refines: [D-53]
supersedes: []
superseded_by: []
enforced_by:
  - sim/tests/mocks::clients_resync_after_their_queued_transactions_are_lost
  - sim/tests/mocks::a_full_queue_rejects_submissions_and_counts_them_per_client
---

# D-62: Clients: each client sends to a home node, so its transactions queue in order

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E3.1 to E3.4. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-53](D-53-workload-seeded-clients-sign-toy-transactions.md).

## Options considered

Not recorded when decided.

## Decision

Clients (refines D-53): each client sends to a home node, so its transactions queue in order, and moves to another node when its home is down. It reads its applied nonce from its home node; if that nonce has not moved for `resync_ms` (2 s by default) while the client is ahead, it rewinds and resends. Shares add malformed bodies and cross-node duplicates of the last transaction

## Consequences

Lost queues and gapped nonces no longer strand a client forever, and duplicates reach execution as stale receipts.

## Confirmation

Checked by:

- `sim/tests/mocks::clients_resync_after_their_queued_transactions_are_lost`
- `sim/tests/mocks::a_full_queue_rejects_submissions_and_counts_them_per_client`
