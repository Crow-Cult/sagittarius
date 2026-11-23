---
id: D-174
title: Version 2 by default: the genesis builder and sagittarius-node genesis choose protocol
status: accepted
date: 2026-11-22
deciders: [maintainer]
area: execution
kind: code
refines: []
supersedes: [D-158]
superseded_by: []
enforced_by:
  - config::genesis::tests::the_builder_defaults_to_version_2
  - node/tests/cli::an_exchange_genesis_and_order_transactions
---

# D-174: Version 2 by default: the genesis builder and sagittarius-node genesis choose protocol

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-22, from E6.5, submission, the default and the simulator. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It supersedes [D-158](D-158-version-2-is-opt-in-until-e6-5.md).

## Options considered

Not recorded when decided.

## Decision

Version 2 by default (E6.5; ends D-158's opt-in): the genesis builder and `sagittarius-node genesis` choose protocol version 2 for both applications, with `epoch_length` 10,000, unless asked otherwise; `scripts/devnet.py` and `scripts/bench.py` run version 2 with 1,000-block epochs; test fixtures (`TestNetwork::new`, the simulator's `Setup`) keep their pinned versions 0 and 1, and `TestNetwork::v2` and the `version` fixture key select 2

## Consequences

New chains get epochs and block times without a flag, while the version 0 and 1 vectors, fixture traces and M3 scenarios keep proving the older versions. Short epochs make the devnet and the baseline cross a boundary every few seconds; the baseline still meets every target.

## Confirmation

Checked by:

- `config::genesis::tests::the_builder_defaults_to_version_2`
- `node/tests/cli::an_exchange_genesis_and_order_transactions`
