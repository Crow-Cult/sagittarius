---
id: D-220
title: Protocol version 5 specifies registration, bonds and evidence; operators bond from either account kind and never change; a statement's time is its epoch's end; frozen 28 days; unbonded funds return by themselves once the validator has left the set
status: accepted
date: 2026-11-27
deciders: [maintainer]
area: protocol
kind: code
refines: [D-61, D-112, D-149, D-212, D-217, D-218, D-219]
supersedes: []
superseded_by: []
enforced_by:
  - orderbook/tests/accountability::rust_matches_the_accountability_vectors
  - orderbook/tests/accountability::rust_matches_the_stake_vectors
  - orderbook/tests/accountability::slashing_takes_the_bond_then_unbonding_funds_oldest_first_and_they_stay_frozen
  - orderbook/tests/accountability::before_version_5_stake_entries_and_actions_do_not_decode
  - tools/vectors/gen.py
---

# D-220: Protocol version 5 specifies registration, bonds and evidence; operators bond from either account kind and never change; a statement's time is its epoch's end; frozen 28 days; unbonded funds return by themselves once the validator has left the set

## Context and problem

D-217 to D-219 decided accountability's shape. Specifying it (E9.2) left
four choices that change behaviour, and showed three places where the
decisions as written cannot be executed exactly.

The choices:

1. **How operators bond.** A key account signs transactions; a wallet
   account (D-209) signs only wallet actions, and its agents may only place
   and cancel orders.
2. **Whether a key's operator may change.**
3. **How long an offender stays frozen.** Offences correlate when their
   statements are within the evidence window of each other, and evidence
   may arrive up to a window after a statement, so a penalty can still rise
   for two windows.
4. **How unbonded funds come back.**

The gaps:

1. **A statement's time.** D-218 dates a statement by the block it names.
   A vote or proposal may name a block that never committed, and executed
   state keeps no index from block IDs to times. A height's time is unknown
   too.
2. **Unbonding against evidence.** With statements dated by block, a
   validator that keeps signing while its funds unbond, or whose epoch lasts
   longer than a day, can see its funds released before evidence against
   it expires.
3. **Past sets.** Evidence is checked against its epoch's set (D-218), but
   executed state holds only the current and pending sets.

## Options considered

1. **Bonding:** (a) both account kinds: key accounts with two new
   transaction actions, wallet accounts with two new wallet actions signed
   in the wallet's own format; (b) key accounts only.
2. **Operator:** (a) never changes; (b) may change while nothing is bonded.
3. **Freeze:** (a) 28 days, twice the evidence window; (b) 14 days.
4. **Release:** (a) automatic, at the first block after the release time;
   (b) claimed by the operator.

## Decision

1a, 2a, 3a and 4a, decided 2026-11-27 (E9.2), and for the gaps:

- **A statement's time is the end of its epoch:** the timestamp of the
  epoch's boundary block (D-138). Until the epoch ends, its statements are
  current.
  - This never dates a statement earlier than it was signed, so it cannot
    be used to escape.
  - Evidence is accepted while its epoch has not ended, or ended at most
    the evidence window ago.
  - Offences correlate (D-219) when their times are within the window of
    each other; an offence of the current epoch counts as now.
- **Unbonded funds wait for the validator to leave.**
  - Funds become releasable at the later of their request time and the end
    of the last epoch the validator served, plus the unbonding period.
  - Never while the validator is in the current or pending set, and never
    while it is frozen.
  - So every statement the bond backed stays slashable for the whole
    evidence window, however long epochs last. This refines D-218's
    unbonding.
- **The set travels with the evidence.** Executed state keeps, for each
  epoch still within the window, its set hash, total power and end time.
  Evidence carries the offender's epoch's whole set (at most 128 entries,
  D-15), and is refused unless that set hashes to the recorded set hash.
- **One penalty per key.** Once a key is caught, any further evidence
  against it is refused. It is already removed for good, and its penalty is
  raised only by other offenders' evidence (D-219). This refines D-218's
  rule of one penalty per slot.
- **Exact integers.** Shares and rates are parts per billion, rounded down.
  The amount slashed is the base times the rate, rounded down. The base is
  the bond plus the unbonding funds when the key is caught, and is taken
  from the bond first, then unbonding funds oldest first.
- **Encodings** (in [orderbook.md](../orderbook.md#stake-evidence-and-slashing-m9-d-217-to-d-220)):
  - payload entry kinds `0x04` evidence and `0x05` operator registration;
  - transaction actions `0x04` Bond and `0x05` Unbond;
  - wallet actions `0x02` Bond and `0x03` Unbond, with their EIP-712 types
    and Solana texts;
  - state elements `0x06` to `0x0C`;
  - receipts `0x08` (registration) and `0x09` (evidence), wallet outcomes
    4 to 9, set-change outcome 6;
  - genesis's bond section;
  - three new domains.
- **The set that takes over** is fixed when the boundary block executes:
  the pending set, or the current one, minus caught keys and minus members
  whose bond is below the minimum. The boundary claim names it. With none
  left, the chain halts at the boundary (D-219).

## Consequences

- **Good.** Every rule is a function of executed state and committed
  entries, so the Python reference and the vectors fix it before the Rust
  is written.
- **Good.** A validator can never get its bond back while evidence against
  anything it signed could still arrive.
- **Bad.** Dating statements by their epoch's end keeps evidence a little
  longer than D-218's 14 days after signing: up to one epoch longer.
- **Bad.** Evidence is large, about 9 KB with a full set of 128. Evidence is
  rare.
- **Bad.** A departing validator waits the whole unbonding period after it
  leaves the set, not after it asks.

## Confirmation

Proposed until E9.3 and E9.4 implement it. `crates/orderbook/tests/vectors/accountability.txt`,
from the independent reference in `tools/vectors/gen.py`, fixes every
encoding and rule; its own checks run each time it is generated.
