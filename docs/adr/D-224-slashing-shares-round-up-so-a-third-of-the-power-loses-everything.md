---
id: D-224
title: Slashing shares round up, so caught keys holding a third of a set's power together always lose everything
status: accepted
date: 2026-11-28
deciders: [maintainer]
area: protocol
kind: code
refines: [D-219, D-220]
supersedes: []
superseded_by: []
enforced_by:
  - orderbook/tests/accountability::a_third_of_the_power_caught_together_loses_everything
  - orderbook/tests/accountability::frozen_offenders_are_raised_across_epochs_and_rates_never_fall
  - tools/vectors/gen.py
---

# D-224: Slashing shares round up, so caught keys holding a third of a set's power together always lose everything

## Context and problem

D-219 slashes an offender `max(5%, 3 × s)`, capped at 100%, where `s` is the share of
power caught in the window. Its intent, and M9's exit gate, is that validators holding a
third of the power who equivocate together lose everything.

D-220 computes each share in whole ppb, rounded down: `⌊power · 10^9 / total⌋`. A
third is never a whole number of ppb, so tripled shares that add up to a third fall
short of the cap. E9.5's execution test caught it: two of six validators caught together
were slashed at 999,999,999 ppb and lost 9,999 of 10,000. The same happens with a single
offender holding a third, and with a third split across any number of offenders.

Version 5 is opt-in and unreleased, so the rule is cheap to change now.

## Options considered

1. **Round shares up:** `⌈power · 10^9 / total⌉`.
2. **Keep rounding down, and record it:** a third loses all but at most 3 ppb per
   offender.
3. **Triple before dividing:** `⌊3 · power · 10^9 / total⌋`. Exact for one offender
   holding a third, but a third split across several can still round below the cap.

## Decision

Option 1, decided 2026-11-28 (E9.5).

- **The rule.** `share(o) = ⌈power(o) · 10^9 / total(o)⌉` ppb. Everything else in
  D-220's rate is unchanged.
- **Why it holds.** Shares of one set that add up to at least a third, each rounded up,
  add up to at least `10^9 / 3`. Tripled, they reach `CAP`, however the third is split.
- **What it costs.** An inexact share costs an offender less than 1 ppb more than
  exact arithmetic. Exact shares are unchanged.
- **Where it lands.**
  - `orderbook.md`'s rate, and the reference in `tools/vectors/gen.py`.
  - The executor's `Caught::share`.
  - A new vector, `rule.third`: one of six caught at 500,000,001 ppb, then two of six
    both at the cap. The reference also asserts that three of nine reach the cap.
  - No existing vector changed: every share in them was exact.

## Consequences

- **Good.** D-219's intent holds exactly: a third of the power caught together loses
  everything.
- **Good.** The fix is one division.
- **Bad.** Rates whose shares are inexact differ from version 5 as first specified, by
  at most 3 ppb per offender. No chain ran that rule outside tests.

## Confirmation

`orderbook/tests/accountability::a_third_of_the_power_caught_together_loses_everything`
checks the two-of-six case against `rule.third`. The rounded-up 2/9 share appears in
`orderbook/tests/accountability::frozen_offenders_are_raised_across_epochs_and_rates_never_fall`.
`tools/vectors/gen.py --check` passes. Mutants: rounding down in either the executor or
the reference is caught.
