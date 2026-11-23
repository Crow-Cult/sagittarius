---
id: D-24
title: Protocol context = chain_id
status: accepted
date: 2026-10-31
deciders: [maintainer]
area: types
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - types::context::tests::encodes_as_chain_id_then_version
  - config::genesis::tests::every_field_changes_the_chain_id_and_genesis_block
  - testkit/tests/certs::signatures_do_not_cross_chains
---

# D-24: Protocol context = chain_id

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-10-31, from M0 and M1. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Protocol context = `chain_id` (BLAKE3 of the canonical genesis config, 32 bytes) and `protocol_version` (`u16`, currently 0)

## Consequences

One value serves as both chain ID and config hash.

## Confirmation

Checked by:

- `types::context::tests::encodes_as_chain_id_then_version`
- `config::genesis::tests::every_field_changes_the_chain_id_and_genesis_block`
- `testkit/tests/certs::signatures_do_not_cross_chains`
