---
id: D-221
title: E9.3 runs version 5 with genesis bonds; nodes catch conflicting statements among the current and previous epoch's, hold evidence in their own pool of 64 that is persisted, gossiped and proposed first, and journal state claims before signing them
status: accepted
date: 2026-11-27
deciders: [maintainer]
area: node
kind: code
refines: [D-04, D-87, D-107, D-146, D-173, D-218, D-219, D-220]
supersedes: []
superseded_by: []
enforced_by:
  - node/tests/accountability::an_equivocating_validator_is_caught_slashed_and_removed_at_the_boundary
  - node/tests/accountability::a_node_refuses_a_state_claim_that_conflicts_with_one_it_signed
  - node::evidence::tests::the_detector_reports_a_second_different_statement_for_a_slot
  - node::evidence::tests::each_signer_keeps_only_its_share_and_old_epochs_are_pruned
  - node::evidence::tests::the_pool_holds_one_per_kind_and_subject_and_at_most_max
  - orderbook/tests/accountability::rust_matches_the_accountability_vectors
  - orderbook/tests/accountability::evidence_is_caught_slashed_at_the_correlated_rate_and_burnt
  - orderbook/tests/accountability::a_lone_small_offender_pays_the_floor
  - orderbook/tests/accountability::frozen_offenders_are_raised_across_epochs_and_rates_never_fall
  - orderbook/tests/accountability::every_refusal_comes_in_order
  - orderbook/tests/accountability::a_caught_key_leaves_the_next_set_for_good
  - orderbook/tests/accountability::with_every_member_caught_the_chain_halts_at_the_boundary
  - orderbook/tests/accountability::before_version_5_evidence_is_malformed_and_genesis_refuses_bonds
---

# D-221: E9.3 runs version 5 with genesis bonds; nodes catch conflicting statements among the current and previous epoch's, hold evidence in their own pool of 64 that is persisted, gossiped and proposed first, and journal state claims before signing them

## Context and problem

D-217 to D-220 decided and specified accountability. E9.3 puts evidence in
the node. Four questions were open:

- **Scope.** Catching an offender needs something to slash. Registration,
  bonding and unbonding (D-220) are a second, larger body of work.
- **The evidence path.** Evidence has no sender, nonce or fee, so the
  mempool's lanes (D-86, D-214) don't fit it, yet it must reach a proposer
  and outlive restarts (D-218: persisted before it is acted on).
- **Detector memory.** Spotting a conflict means remembering what each
  member signed. Votes arrive every view from every member.
- **The honest side.** The safety journal (D-04) stops a node signing two
  proposals or votes for one slot. Nothing stops it signing two state
  claims, which D-218 makes slashable, after a restart into changed
  execution.

## Options considered

Scope:

1. **Catch now, manage stake next.** Version 5 chains run with bonds from
   genesis. Execution catches, slashes, burns and removes. E9.4 adds
   registration, Bond, Unbond and release.
2. **All of version 5 at once.** One large change.
3. **The node only.** Evidence detected and gossiped but not executed.

Evidence path:

1. **Its own small pool, first in blocks.**
2. **Through the mempool,** with a lane of its own.
3. **Operators submit it;** nodes don't detect.

Detector memory:

1. **The current and previous epoch,** capped.
2. **The whole evidence window.**
3. **The current epoch only.**

The honest side:

1. **Journal state claims** before signing them.
2. **Rely on determinism.**

## Decision

Option 1 of each, decided 2026-11-27 (E9.3).

- **Version 5 runs.** A version 5 genesis names its bonds (D-220).
  Execution catches with committed evidence, slashes at the correlated
  rate, freezes, burns, and removes the offender at the boundary, as D-219
  and D-220 specify. Registration, Bond, Unbond and release come in E9.4;
  until then version 5 entries other than evidence are malformed.
- **Execution's checks are the node's.** `check_evidence` runs every check
  executing the evidence would, without changing state, at the latest
  executed block's time. The node admits only evidence that would catch
  someone, and drops it once execution would refuse it: committed (the
  offender caught) or too old.
- **The detector.**
  - It remembers the first proposal, vote and state claim each member signed
    for each slot, keyed by epoch, signer and slot (D-218's pairs), for the
    current and previous epoch.
  - It records only statements sent by their own signer, so no member can
    write into another's memory.
  - It is capped at 200,000 statements. Each signer gets an equal share of
    that over two epochs' sets, and past its share its own oldest go first.
  - Statements are stored unverified: verifying every vote again would
    double the loop's signature work. Only a conflict is verified. When both
    statements verify, the pair is evidence. When the remembered one was
    forged, the genuine one replaces it.
- **The pool.**
  - At most 64 entries, one per offender, admitted by execution's checks.
  - Each entry is written to the node's store, durably, before it is held
    or sent, and held again at start-up.
  - Evidence a node caught itself, or got from a client through
    `POST /entry`, is its own: sent in `Entries` messages at once, and
    every 2 s until committed.
  - Gossiped evidence is admitted by the same checks and never forwarded
    again (D-87).
  - Proposals carry the pool first, after a set change (D-173), within the
    block's limits, skipping evidence an uncommitted ancestor already
    carries.
  - Gossiped evidence is decoded and both its signatures verified off the
    loop (D-107). Evidence that does not decode or verify mutes its peer,
    as for transactions (D-146).
  - `GET /tx/{id}` finds committed evidence by its ID (D-220).
- **The claim journal.**
  - On version 5, before signing a state claim, a node writes it durably,
    keyed by epoch, height and commitment.
  - It keeps claims back to the oldest epoch execution still accepts
    evidence for (D-220's records), so the journal covers the window.
  - If the journal already holds a different claim for the slot, the node
    refuses to sign. It logs why, counts it, and signs no more state claims
    until restarted. It still follows consensus and checks certificates
    against its own roots (D-127).
- **Reported.** `/status` counts equivocations caught, evidence admitted,
  held and refused, and claims refused.

## Consequences

- **Good.** An equivocating member is caught by the node that receives
  both statements. The evidence survives that node's restart, reaches every
  validator, and is committed by whichever honest node leads next.
- **Good.** No honest node signs two state claims for one slot, whatever
  happens to its execution between restarts. With D-04 that covers every
  slashable statement.
- **Good.** Anyone can still submit evidence through any node.
- **Bad.** Detection sees only what reaches a node directly. Votes go to
  the next leader (D-98), so a double vote is caught by that leader. A
  leader that sends one block to some validators and another to the rest
  is caught only if one node receives both proposals. E9.5's model work
  decides whether nodes should also relay or fetch signed proposals.
- **Bad.** Version 5 adds two durable writes per certified height (every
  10 blocks) for the claim journal.
- **Bad.** Up to 200,000 remembered statements, a few tens of MB.
- **Bad.** Until E9.4, the minimum bond's boundary check cannot be reached:
  only Unbond lowers a bond below it.

## Confirmation

The verification review's required case (2026-11-10), in node tests: a
member signs two conflicting votes; the node that receives both keeps
both signed statements, verifies them against the epoch's set and persists
the evidence before acting on it; it holds it across a restart, gossips it
and proposes it; every node commits it, slashes the offender 3 × its share
and burns it; the offender is gone from the next epoch's set; and a node
whose journal holds a different claim refuses to sign. Execution's rules
against E9.2's vectors in `orderbook/tests/accountability`.
