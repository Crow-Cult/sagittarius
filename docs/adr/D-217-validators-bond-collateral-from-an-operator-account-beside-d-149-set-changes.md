---
id: D-217
title: Validators bond collateral in a genesis-named asset from an operator account their consensus key names; power stays as D-149's signed set changes decide
status: accepted
date: 2026-11-27
deciders: [maintainer]
area: protocol
kind: code
refines: [D-149, D-173, D-209]
supersedes: []
superseded_by: []
enforced_by:
  - orderbook/tests/accountability::a_validator_registers_bonds_unbonds_and_is_paid_back_once_out_of_the_set
  - orderbook/tests/accountability::a_member_that_unbonds_below_the_minimum_leaves_and_is_paid_after_its_epoch
  - orderbook/tests/accountability::a_wallet_account_operates_a_validator
  - node/tests/accountability::stake_is_registered_bonded_and_paid_back_through_any_node
  - scripts/devnet.py
---

# D-217: Validators bond collateral in a genesis-named asset from an operator account their consensus key names; power stays as D-149's signed set changes decide

## Context and problem

M9 makes misbehaviour provable and costly (D-218, D-219). Something must be
at stake for "costly" to mean anything. Today a validator's power is
whatever more than two thirds of the outgoing set sign into the next one
(D-149), and nothing on chain belongs to a validator. Three questions:

1. **The model.** Does power come from stake, or does stake only back the
   power a set change grants?
2. **The asset.** M10 has not decided whether the chain has a native token.
3. **Who bonds.** The consensus key signs every vote and lives on a server.

## Options considered

1. Model:
   - a. **Bonded collateral.** Power stays as D-149's set changes decide;
     every member must also have at least a minimum bond, and that bond is
     what is slashed.
   - b. **Power from bonded stake.** The next set and its powers are
     computed at each boundary from bonds, as in Cosmos. It replaces D-149
     as the source of power and decides the economics ahead of M10.
   - c. **Evidence and removal only.** No balances at stake until M10.
2. Asset:
   - a. **Named in genesis,** with the minimum bond. The devnet gets a
     dedicated asset that does not trade.
   - b. **USDC,** the quote asset already listed.
   - c. **Any listed asset,** valued at a price, which needs an oracle.
3. Bonder:
   - a. **An operator account** the consensus key names once.
   - b. **The consensus key's own account.**
   - c. **Anyone,** that is, delegation.

## Decision

1a, 2a and 3a, decided 2026-11-27 (E9.1).

- **Power is unchanged.** D-149's quorum-signed set changes still name the
  next set and its powers. Stake backs that power; it does not grant it.
- **A minimum bond.** At each boundary, the set that takes over keeps only
  members whose operator has at least the minimum bond for them. Without
  one, a member leaves, as an offender does (D-219).
- **The asset.**
  - Genesis names the bond asset and the minimum bond.
  - The devnet's genesis adds a dedicated asset that has no market and is
    given to the genesis validators' operators, bonded at genesis.
  - M10 may point the parameter at a native token; the slashing rules do
    not change.
- **Operators.**
  - A validator's consensus key signs, once, a registration naming its
    operator account: a wallet account (D-209) or a key account.
  - Only that account bonds, unbonds and receives unbonded funds.
  - The consensus key never controls money.
  - One operator per validator key, and no delegation: delegation is an
    economic design question for M10.
- **Unbonding.** It completes after a delay by block time (D-218's
  unbonding period), always longer than the window in which evidence is
  accepted. Until then the funds can still be slashed.
- **On chain.** Registrations, bonds and unbonding funds are state elements,
  provable against the certified tree (D-202).
- **What changes.** These are a new protocol version, specified in E9.2.

## Consequences

- **Good.** Accountability without deciding M10's economics. Power keeps
  the governance it has, and stake makes misbehaviour cost.
- **Good.** A compromised consensus key can sign votes, but cannot move or
  unbond the collateral.
- **Bad.** Two things to manage per validator: its power, signed by the set,
  and its bond, held by its operator. A member whose bond lapses leaves at
  the next boundary, even if the set signed it in.
- **Bad.** Until M10 the devnet's bond asset has no value: the rules are
  tested, but nothing real is at risk.

## Confirmation

Proposed until E9.4 implements it: bonds, unbonding with the delay, the
minimum enforced at a boundary, and registrations, checked against
E9.2's vectors.
