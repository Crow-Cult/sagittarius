---
id: D-222
title: E9.4 manages stake; registrations share the evidence pool; a validator's stake is read and proven per validator; the devnet runs version 5 opt-in; the SDK builds, signs and verifies stake but no screen yet
status: accepted
date: 2026-11-27
deciders: [maintainer]
area: node
kind: code
refines: [D-205, D-214, D-217, D-220, D-221]
supersedes: []
superseded_by: []
enforced_by:
  - orderbook/tests/accountability::rust_matches_the_stake_vectors
  - orderbook/tests/accountability::a_validator_registers_bonds_unbonds_and_is_paid_back_once_out_of_the_set
  - orderbook/tests/accountability::a_member_that_unbonds_below_the_minimum_leaves_and_is_paid_after_its_epoch
  - orderbook/tests/accountability::slashing_takes_the_bond_then_unbonding_funds_oldest_first_and_they_stay_frozen
  - orderbook/tests/accountability::a_wallet_account_operates_a_validator
  - orderbook/tests/accountability::before_version_5_stake_entries_and_actions_do_not_decode
  - node/tests/accountability::stake_is_registered_bonded_and_paid_back_through_any_node
  - node/tests/cli::a_version_5_genesis_registrations_and_bonds
  - node::evidence::tests::the_pool_holds_one_per_kind_and_subject_and_at_most_max
  - web/sdk/test/stake.test.ts
  - web/sdk/test/light.test.ts
  - scripts/devnet.py
---

# D-222: E9.4 manages stake; registrations share the evidence pool; a validator's stake is read and proven per validator; the devnet runs version 5 opt-in; the SDK builds, signs and verifies stake but no screen yet

## Context and problem

E9.3 (D-221) runs version 5 with bonds set at genesis. E9.4 adds the rest
of D-220:

- registration entries;
- Bond and Unbond, from key accounts and wallet accounts;
- the automatic release of unbonding funds;
- the minimum bond at a boundary, reachable once bonds can fall.

Four questions were open:

- **Carrying registrations.** A registration has no sender, nonce or fee,
  like evidence. How does it reach a proposer?
- **Reads.** How do clients see stake, and can the light client check it?
- **Running it.** Version 5 had no live network: the genesis command
  could not write bonds.
- **The web.** How much of this reaches the SDK and the app?

## Options considered

Registrations:

1. **Reuse the evidence pool** (D-221): one path for both kinds that carry
   no nonce.
2. **A pool of their own.**
3. **Through the mempool,** with a lane keyed by validator.

Reads:

1. **One validator read plus proofs,** verified by the SDK's light client.
2. **Reads only;** proofs later.
3. **Fold stake into `/validators`.**

The devnet:

1. **Now, opt-in;** version 4 stays the default.
2. **Leave it to E9.5.**
3. **Now, and make version 5 the default.**

The web:

1. **The SDK only.**
2. **The SDK and an operator page in the app.**
3. **Nothing yet.**

## Decision

Option 1 of each, decided 2026-11-27 (E9.4).

- **Execution.** As D-220 specifies:
  - **Registration.** Checked in order: decode, the key usable (D-142),
    the signature, then `Removed`, `AlreadyRegistered` or `Registered`.
  - **Bond and Unbond.** Transaction actions run in phase A. Wallet actions
    run at admission, after the wallet's signature and nonce. Checked in
    order:
    - Bond: `NotOperator`, `KeyRemoved`, `ZeroAmount`, `InsufficientBalance`.
    - Unbond: `NotOperator`, `ZeroAmount`, `InsufficientBond`.

    Unbonded funds are dated by their block's time, and funds asked in the
    same block add up.
  - **Release.** Before a block's entries, each unbonding entry is
    released when all of these hold:
    - its validator is in neither the current nor the pending set;
    - it is not frozen;
    - the block's time is at least the release time,
      `max(requested_at, served_until) + U`.
  - **Before version 5.** Registrations, Bond and Unbond are `Malformed`,
    and a transaction's nonce still advances.
- **Zero amounts.** A wallet Bond or Unbond of 0 decodes, and execution
  refuses it as `ZeroAmount`, like a transaction's. The reference had
  refused it at decoding while the spec listed outcome 10. `gen.py` now
  agrees with the spec; no vector changed.
- **The pool.**
  - It holds evidence and registrations, keyed by kind and validator: at
    most 64, one per kind and validator.
  - Each entry is stored under its ID, so the two kinds never collide.
  - Registrations are admitted by execution's checks
    (`check_registration`) and checked off the loop (D-107). A forged one
    mutes its peer (D-146).
  - Registrations are gossiped, re-sent, proposed after evidence, and
    pruned once registered, like evidence (D-221).
- **Reads.**
  - **`GET /validator/{id}`** returns, from the executed state:
    - the operator, the bond and each unbonding entry, with the time it
      can return at the earliest;
    - served-until;
    - whether the validator is in the current or pending set;
    - its offence record, with the end of its freeze;
    - the bond asset, the minimum bond and the latest block's time.
  - **`GET /proof/validator/{id}?unbonding=T1,T2`** proves, at the newest
    certified height, each present or absent:
    - the registration, the bond, the offence and served-until;
    - the unbonding entry asked at each time given, at most 16.

    Which unbonding times exist is not provable without range proofs. The
    read lists them, and the client asks for those.
  - The SDK's `LightClient.verifyStake` checks every element against the
    certified root and returns the proven values.
- **The CLI and the devnet.**
  - **`genesis --protocol-version 5`** adds the `STAKE` asset. It funds
    every funded account with `STAKE` too, and bonds each genesis
    validator. Defaults: a bond of 10,000, a minimum of 1,000, a 14-day
    window and 15-day unbonding; flags override each. Each validator's
    operator is named by `--operator`, or else the account of its own
    consensus key.
  - **`register`** signs a registration with a consensus key.
  - **`tx --bond` and `--unbond`** build the actions.
  - **`scripts/devnet.py --protocol-version 5`**, in CI with the light
    client:
    - the joiner registers its operator and bonds the minimum before the
      set change; without that, the boundary would drop it;
    - after the change, the leaver unbonds its whole bond, and every node
      pays it back the unbonding period after its last epoch ended;
    - the light client proves the joiner's stake on every node.
- **The SDK.**
  - It builds and signs registrations.
  - It builds Bond and Unbond as transaction actions and as wallet
    actions: EIP-712 `BondStake` and `UnbondStake`, and the Solana text in
    both formats.
  - It reads version 5 genesis files, the new receipts, reasons and
    outcomes, and the stake elements.
  - It calls the two routes, and is checked against
    `accountability.txt`.
  - The app only names the new receipts and reasons. There are no
    operator screens: operators are few and can use the CLI or a script.

## Consequences

- **Good.** Version 5 is complete apart from the exit gate, and runs live
  with real registrations, bonds and releases.
- **Good.** One small pool and one path serve every entry with no nonce.
- **Good.** A client can verify a validator's stake from the genesis
  file alone, like accounts, orders and agents.
- **Bad.** The proof covers only the unbonding times asked for. A node
  that hides an unbonding entry from the read can't be caught by a proof
  of the others; a range proof would close that.
- **Bad.** Using its own consensus key's account as an operator, the
  CLI's default, puts the operator's funds behind the key a validator
  keeps online. That is fine for a devnet; real operators should name
  another account with `--operator`.
- **Bad.** No screen shows stake yet; the SDK is ready for one.

## Confirmation

In `orderbook/tests/accountability`:

- E9.2's stake vectors in Rust;
- registering, bonding and unbonding with every refusal in order;
- release once out of the set, and not a block early;
- a member that unbonds below the minimum leaves at the boundary and is
  paid after its last epoch;
- slashing that takes the bond, then the oldest unbonding funds, which
  stay frozen until 2W after the offence;
- a wallet account as operator;
- version 4 refusing all of it.

In `node/tests/accountability`: the same through four nodes and the API,
proofs included. In `node/tests/cli`: the genesis, `register` and
`tx --bond`. And the SDK's tests, and the version 5 devnet.
