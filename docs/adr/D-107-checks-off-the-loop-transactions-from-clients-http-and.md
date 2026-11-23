---
id: D-107
title: Checks off the loop: transactions from clients (HTTP) and gossip are checked on Tokio's
status: accepted
date: 2026-11-05
deciders: [maintainer]
area: node
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - node/tests/gossip::junk_proposals_cost_no_signature_checks_and_faulty_gossip_mutes_its_peer
  - types::transaction::tests::batched_entries_answer_as_decode_then_verify
---

# D-107: Checks off the loop: transactions from clients (HTTP) and gossip are checked on Tokio's

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-05, from E4.9, throughput. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Checks off the loop: transactions from clients (HTTP) and gossip are checked on Tokio's blocking pool before they reach the runtime loop, and a proposal's transactions are checked there while the proposal goes on at once

## Consequences

The consensus loop never waits on signature arithmetic; with one validator per machine this scales with cores. The checks only fill the D-106 memory; the mempool and executor still decide.

## Confirmation

Checked by:

- `node/tests/gossip::junk_proposals_cost_no_signature_checks_and_faulty_gossip_mutes_its_peer`
- `types::transaction::tests::batched_entries_answer_as_decode_then_verify`
