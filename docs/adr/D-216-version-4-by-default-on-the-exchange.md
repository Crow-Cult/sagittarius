---
id: D-216
title: Version 4 by default on the exchange, version 2 on the key-value application; the devnet key stays beside wallets
status: accepted
date: 2026-11-27
deciders: [maintainer]
area: execution
kind: code
refines: [D-181, D-212]
supersedes: [D-207]
superseded_by: []
enforced_by:
  - config::genesis::tests::the_builder_defaults_to_version_4_for_the_exchange_and_2_otherwise
  - node/tests/cli::an_exchange_genesis_and_order_transactions
  - scripts/devnet.py
  - .github/workflows/ci.yml
---

# D-216: Version 4 by default on the exchange, version 2 on the key-value application; the devnet key stays beside wallets

## Context and problem

Protocol version 4 adds wallet accounts and agents (D-212). It was opt-in
until W4 closed, as version 3 was until M8 closed (D-207). W4.7 completes
it: the app connects Ethereum and Solana wallets. Two questions were left:

1. **The default.** Should new exchange chains start on version 4?
2. **The devnet key** (D-181), the browser key the app has offered since
   W1. Should it go now that wallets work?

## Options considered

1. **Version 4 by default; keep the devnet key.** Connecting a wallet is the
   app's main path, and "Use a devnet key" its second, for scripts, tests
   and browsers without a wallet.
2. **Keep version 3; version 4 stays opt-in.** Wallets work only on chains
   created with `--protocol-version 4`.
3. **Version 4 by default; drop the devnet key.**

## Decision

Option 1, decided 2026-11-27 (W4.7).

- **The default.** Unless a version is asked for, the genesis builder and
  `sagittarius-node genesis` choose version 4 for the exchange and version
  2 for the key-value application, both with `epoch_length` 10,000.
- **The scripts.** `scripts/devnet.py`, `scripts/bench.py` and the
  end-to-end suite use the node's default. `devnet.py --protocol-version 3`
  and `--protocol-version 2` run the older exchanges.
- **Older versions.** Versions 0 to 3 stay valid for existing chains. Test
  fixtures keep their pinned versions.
- **The devnet key** stays (D-181), second to the wallets.

## Consequences

- **Good.** A new exchange chain takes wallets without a flag. The devnet,
  the end-to-end suite and the baseline all run what a new chain runs.
- **Good.** Nothing costs more for chains with no agents: version 4 adds
  entry kinds and a tree element, not work per transaction.
- **Good.** CI still runs version 3 and version 2 devnets.
- **Bad.** The default still differs by application; `genesis` prints the
  version it chose.

## Confirmation

- **`config::genesis::tests::the_builder_defaults_to_version_4_for_the_exchange_and_2_otherwise`:**
  the builder's defaults per application, and older versions on request.
- **`node/tests/cli::an_exchange_genesis_and_order_transactions`:** the
  CLI's exchange genesis is version 4 with 10,000-block epochs, and older
  versions on request.
- **`scripts/devnet.py` in CI (`.github/workflows/ci.yml`):**
  - the default devnet is a version 4 exchange, checked by the light client
    and the SDK's wallet flow;
  - version 3 and version 2 runs.
