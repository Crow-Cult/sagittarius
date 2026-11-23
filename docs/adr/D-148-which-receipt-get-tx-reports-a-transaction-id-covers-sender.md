---
id: D-148
title: Which receipt GET /tx reports: a transaction ID covers sender, nonce and body but not the
status: accepted
date: 2026-11-10
deciders: [maintainer]
area: node
kind: code
refines: [D-88]
supersedes: []
superseded_by: []
enforced_by:
  - node::runtime::tests::the_index_keeps_the_copy_that_took_effect_and_ignores_bad_signatures
---

# D-148: Which receipt GET /tx reports: a transaction ID covers sender, nonce and body but not the

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-10, from the E5.6 audit. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-88](D-88-submission-endpoint-http-with-json-axum-bound-to-localhost.md).

## Options considered

Not recorded when decided.

## Decision

Which receipt `GET /tx` reports (E5.6 audit; refines D-88): a transaction ID covers sender, nonce and body but not the signature, so several payload entries can share one. The index keeps the receipt of the copy that took effect (applied, or a correctly signed and sequenced body that does not decode, which also uses the nonce), else the first correctly signed copy's, replaced only by one that took effect; an entry whose signature fails is not indexed at all

## Consequences

The index used to keep the newest copy's receipt: a Byzantine leader's bad-signature copy showed as the transaction's result until the real one committed, and any later copy (a replay, or the repeated nonce D-144 allows when a parent changes) replaced `applied` with `stale` for good. Execution was never affected; the nonce rule applies a transaction once. A bad-signature receipt says nothing about the transaction its ID names, and honest clients never cause one (admission refuses them).

## Confirmation

Checked by:

- `node::runtime::tests::the_index_keeps_the_copy_that_took_effect_and_ignores_bad_signatures`
