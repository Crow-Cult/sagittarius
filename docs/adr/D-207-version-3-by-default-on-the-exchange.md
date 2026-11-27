---
id: D-207
title: Version 3 by default on the exchange, version 2 on the key-value application
status: superseded
date: 2026-11-25
deciders: [maintainer]
area: execution
kind: code
refines: [D-203]
supersedes: [D-174]
superseded_by: [D-216]
enforced_by:
  - node/tests/cli::an_exchange_genesis_and_order_transactions
  - scripts/devnet.py
  - .github/workflows/ci.yml
---

# D-207: Version 3 by default on the exchange, version 2 on the key-value application


Superseded by [D-216](D-216-version-4-by-default-on-the-exchange.md) (W4.7): version 4 is the exchange's default.
## Context and problem

Protocol version 3 certifies commitment version 2, the state tree, beside
commitment 1 (D-203), so a browser can verify an account's balances, nonce
and orders against a root its validators signed (D-197 to D-199). D-203 made
it opt-in until M8 closed (E8.7), while D-174 made version 2 the default for
both applications. Version 3 needs the exchange: the key-value application
has no state tree (`GenesisError::TreeNeedsExchange`).

## Options considered

1. **Version 3 for the exchange.** The genesis builder and
   `sagittarius-node genesis` choose version 3 for the exchange and keep
   version 2 for the key-value application; the devnet and the baseline
   follow the node's default.
2. **Version 3 wherever it can be, and no default otherwise.** As option 1,
   but a key-value genesis needs an explicit `--protocol-version 2`, so the
   default never differs by application.
3. **Keep version 2 by default.** Version 3 stays opt-in; the exit gate uses
   it explicitly.

## Decision

Option 1 (decided 2026-11-25, E8.7). Unless a version is asked for, the
genesis builder and `sagittarius-node genesis` choose protocol version 3 for
the exchange and version 2 for the key-value application, both with
`epoch_length` 10,000 (D-174's rule for the key-value application stands).
`scripts/devnet.py` and `scripts/bench.py` use the node's default for their
application, with 1,000-block epochs; `devnet.py --protocol-version 2` runs
a version 2 exchange. Versions 0 to 2 stay valid for existing chains. Test
fixtures keep their pinned versions.

## Consequences

- Good: a new exchange chain is verifiable by browsers without a flag; the
  devnet, the end-to-end suite and the baseline all run what a new chain
  runs.
- Good: CI still runs a version 2 exchange devnet, so commitment 1 alone
  stays covered.
- Bad: every certified height now carries two state signatures per
  validator, and every exchange node keeps the tree (D-204's cost is now the
  default's): the [baseline](../m4-baseline.md) is re-measured on version 3.
- Bad: the default differs by application; `genesis` prints the version it
  chose.

## Confirmation

- `config::genesis::tests::the_builder_defaults_to_version_3_for_the_exchange_and_2_otherwise`:
  the builder's defaults per application, and version 2 on request.
- `node/tests/cli::an_exchange_genesis_and_order_transactions`: the CLI's
  exchange genesis is version 3 with 10,000-block epochs, versions 2 and 1 on
  request.
- `scripts/devnet.py` in CI (`.github/workflows/ci.yml`): the default devnet
  is a version 3 exchange checked by the light client, and a version 2 run.
