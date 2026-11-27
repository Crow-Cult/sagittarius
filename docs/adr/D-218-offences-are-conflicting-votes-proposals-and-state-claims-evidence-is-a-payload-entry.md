---
id: D-218
title: Offences are two conflicting votes, proposals or state claims for one slot; evidence is a payload entry accepted for 14 days of block time, and unbonding takes 15
status: accepted
date: 2026-11-27
deciders: [maintainer]
area: protocol
kind: code
refines: [D-04, D-127, D-149, D-203]
supersedes: []
superseded_by: []
enforced_by:
  - orderbook/tests/accountability::every_refusal_comes_in_order
  - orderbook/tests/accountability::evidence_is_caught_slashed_at_the_correlated_rate_and_burnt
  - node/tests/accountability::an_equivocating_validator_is_caught_slashed_and_removed_at_the_boundary
  - orderbook/tests/accountability::a_member_that_unbonds_below_the_minimum_leaves_and_is_paid_after_its_epoch
---

# D-218: Offences are two conflicting votes, proposals or state claims for one slot; evidence is a payload entry accepted for 14 days of block time, and unbonding takes 15

## Context and problem

A validator signs five kinds of statement: proposals, votes, timeouts,
state claims (D-127, D-203) and set-change signatures (D-149). Safety holds
while Byzantine power stays below a third of each epoch's set. Nothing,
though, catches a validator that signs two conflicting statements, and
nothing holds a past set to the boundary certificates it signed
([protocol](../protocol.md#fault-assumption-across-epochs)).

Which pairs are offences must follow from what an honest validator can
sign:

- **Timeouts** sign only `context ‖ epoch ‖ view`. Two timeouts for one view
  are the same bytes, and voting then timing out in one view is honest (the
  timeout only raises `last_voted_view`).
- **Set-change signatures.** Signing two candidate sets for one epoch is
  honest: D-149 lets the first committed one win.
- **Downtime** happens to honest validators under partitions.

## Options considered

1. **Votes, proposals and state claims.** Two of the same kind for one slot
   that differ.
2. **Votes and proposals only.** Consensus equivocation; state claims rely
   on honesty.
3. **Also downtime.** Slashing for missed views.

Evidence windows:

1. **By block time,** as genesis parameters.
2. **By epochs:** the current and two previous epochs.
3. **Unbounded.**

## Decision

Offences option 1, and windows option 1, decided 2026-11-27 (E9.1).

- **Offences.** A validator signed both statements of a pair, in one epoch,
  under one protocol context:
  - **Proposals:** two `ProposalStatement`s for one round naming different
    blocks.
  - **Votes:** two `VoteStatement`s for one view naming different blocks.
  - **State claims:** two `StateStatement`s for one height and one
    commitment that differ in block, root or next set. This covers a past
    set signing a second boundary certificate, within the window.
  - **Not offences:** timeouts, set-change signatures, and being offline.
    Being offline remains grounds for a D-149 set change.
- **Evidence.**
  - Evidence is the pair of signed statements: both bytes and both
    signatures, verified against that epoch's set, which every node holds
    (D-171).
  - Identical statements, different slots and different epochs are not
    evidence.
  - It is a new payload entry kind, in a new protocol version (E9.2). Anyone
    may submit it, and nodes propose what they detect (E9.3).
  - One offence counts once: further evidence of the same offender and slot
    is refused.
  - A node persists what it detects before it acts on it.
- **Windows.** Both by block time (D-138), and both genesis parameters:
  - **Evidence:** accepted while the later of its two statements is at
    most 14 days old by block time. The devnet uses minutes.
  - **Unbonding:** takes 15 days, and must exceed the evidence window by
    at least a day, so evidence always finds the bond.
  - A statement's time is the time of the block it names or certifies. A
    vote or proposal for a block that never committed takes the time of the
    newest committed block of its epoch, so it cannot be backdated.
  - Refined by [D-220](D-220-protocol-version-5-specifies-registration-bonds-evidence-and-slashing.md)
    in E9.2: executed state cannot date a block, so a statement's time is
    its epoch's end, and unbonded funds wait for the validator to leave the
    set.

## Consequences

- **Good.** No honest validator can commit an offence. The crash-safe
  signing journal (D-04) already stops an honest node signing two
  proposals or votes for one slot across restarts. State claims are
  deterministic for honest nodes. E9.4 checks both.
- **Good.** State claims are what light clients (D-198) and B1's withdrawals
  trust. Making them slashable puts collateral behind every certified root.
- **Bad.** Equivocation in one slot is not the only way to break safety.
  Validators that vote against their lock in a later view break safety
  without signing two statements for one slot, and catching that needs the
  certificates they ignored ("amnesia", BFT forensics). E9.4 records it with
  the model: first whether a fork is possible under these rules without a
  same-slot conflict, then what evidence would catch it.
- **Bad.** A node with a determinism bug signs a wrong state root and is
  slashed for it, as it should be. Determinism becomes an operator's
  financial risk.
- **Bad.** Keys compromised more than 14 days after their epoch can still
  sign old boundary certificates unpunished. Weak subjectivity (syncing
  from genesis or a trusted checkpoint) remains the defence.

## Confirmation

Proposed until E9.3 and E9.4 implement it. The verification review's
required case (2026-11-10): evidence keeps both signed statements, verifies
both against the epoch's set, refuses identical statements and different
slots, and is persisted before it is acted on.
