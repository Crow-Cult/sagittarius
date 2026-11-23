---
id: D-157
title: Payload entry kinds: from version 2 every entry is kind ‖ body
status: accepted
date: 2026-11-13
deciders: [maintainer]
area: types
kind: code
refines: [D-149]
supersedes: []
superseded_by: []
enforced_by:
  - testkit/tests/versions::version_2_entries_are_tagged_and_only_transactions_execute
  - testkit/tests/versions::a_maximal_transaction_still_fits_its_tagged_entry
---

# D-157: Payload entry kinds: from version 2 every entry is kind ‖ body

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-13, from E6.2, version 2. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-149](D-149-set-changes-a-set-change-is-a-payload-entry-of-kind-0x01-in.md).

## Options considered

Not recorded when decided.

## Decision

Payload entry kinds (E6.2; refines D-149): from version 2 every entry is `kind ‖ body`, with the payload codec unchanged and entries opaque to consensus; mempools and gossip hold bare transactions and the block builder tags them `0x00`, so the kind byte counts towards `max_tx_bytes` (a submitted transaction may be one byte shorter); both executors give any entry that is not a transaction the `Malformed` receipt until set changes execute (E6.3)

## Consequences

Set changes stay out of both applications' transaction formats without a second payload codec, and an unknown kind is handled like any entry that does not decode.

## Confirmation

Checked by:

- `testkit/tests/versions::version_2_entries_are_tagged_and_only_transactions_execute`
- `testkit/tests/versions::a_maximal_transaction_still_fits_its_tagged_entry`
