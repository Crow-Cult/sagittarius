---
id: D-219
title: An offender loses max(5%, 3 × the share of power caught in the window) of its bond, burnt, and its key leaves the set for good
status: accepted
date: 2026-11-27
deciders: [maintainer]
area: protocol
kind: code
refines: [D-149, D-217, D-218]
supersedes: []
superseded_by: []
enforced_by:
  - orderbook/tests/accountability::evidence_is_caught_slashed_at_the_correlated_rate_and_burnt
  - orderbook/tests/accountability::a_lone_small_offender_pays_the_floor
  - orderbook/tests/accountability::frozen_offenders_are_raised_across_epochs_and_rates_never_fall
  - orderbook/tests/accountability::a_third_of_the_power_caught_together_loses_everything
  - orderbook/tests/accountability::a_caught_key_leaves_the_next_set_for_good
  - orderbook/tests/accountability::with_every_member_caught_the_chain_halts_at_the_boundary
  - orderbook/tests/accountability::slashing_takes_the_bond_then_unbonding_funds_oldest_first_and_they_stay_frozen
  - sim/tests/catalog::the_scenario_matrix_passes_and_renders_the_report
  - scripts/devnet.py
---

# D-219: An offender loses max(5%, 3 × the share of power caught in the window) of its bond, burnt, and its key leaves the set for good

## Context and problem

D-218 names the offences and D-217 the collateral. Three choices remain: how
much is slashed, where it goes, and how the offender leaves the set.

## Options considered

1. Amount:
   - a. **Correlated:** max(5%, 3 × the share of the set's power caught
     within the evidence window), capped at 100%. Ethereum's idea.
   - b. **A fixed 5%,** as in Cosmos.
   - c. **Everything.**
2. Slashed funds:
   - a. **Burnt.**
   - b. **10% to the reporter,** the rest burnt.
   - c. **To the other validators.**
3. Removal:
   - a. **Automatic and for good.**
   - b. **Through a D-149 set change.**
   - c. **Jailed for some epochs,** then back with the same key.

## Decision

1a, 2a and 3a, decided 2026-11-27 (E9.1).

- **The amount.**
  - An offender's penalty is max(5%, 3 × *s*) of its bond, at most 100%.
  - *s* is the share of power caught: summed over every offender caught for
    statements within the evidence window (D-218), each offender's power as
    a share of the set its offence was signed in.
  - One offender's isolated mistake costs 5%. A coordinated attack with a
    third of the power, the amount that can break safety, costs everything.
- **When.**
  - Committed evidence slashes at once, at the rate known then.
  - The offender's bond, unbonding funds included, stays frozen until its
    offence leaves the window.
  - Each later piece of evidence in that window raises every frozen
    offender's penalty to the new rate.
  - All of this follows from committed evidence and block times alone, so
    every node slashes the same amounts.
- **Slashed funds are burnt.** The bond asset's supply falls by exactly the
  amount slashed, and the state records it, so balances stay conserved
  under the rule. Nodes report evidence themselves, so no bounty is paid.
  A bounty could be front-run by proposers, and an offender could recoup
  part of its loss by reporting itself.
- **Removal.**
  - Evidence committed in an epoch removes the offender's key from the set
    that takes over at its end: the signed set, or the current one, minus
    offenders (D-149).
  - The key can never be admitted again: a set change naming it is
    refused.
  - The operator may return under a new key with a new bond, through a
    set change.
  - If every member would leave, the chain halts at the boundary rather
    than run with no set. That needs every validator to have offended or
    let its bond lapse.

## Consequences

- **Good.** Mistakes are survivable and attacks are ruinous; the penalty
  scales with the threat to safety.
- **Good.** Removal needs no cooperation from the rest of the set, so an
  offender cannot keep voting while a set change is negotiated.
- **Bad.** An offender's bond stays frozen for the whole window, since a
  later accomplice can still raise its penalty.
- **Bad.** Removal changes the set D-149 signed. The boundary certificate
  names the set that actually takes over, which differs from the signed
  one whenever an offender is removed. Light clients follow the certified
  next set (D-171), so nothing they check changes.
- **Bad.** Burning shrinks the bond asset's supply; M10's economics must
  allow for it.

## Confirmation

Proposed until E9.4 implements it: the rate, freezing and raising, burning
with conservation, removal at the boundary and the permanent bar, in
execution tests and simulator scenarios, against E9.2's vectors.
