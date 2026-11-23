---
id: D-146
title: Checks before work: a proposal's transactions are checked off the loop only once the block
status: accepted
date: 2026-11-10
deciders: [maintainer]
area: node
kind: code
refines: [D-107, D-141]
supersedes: []
superseded_by: []
enforced_by:
  - node/tests/gossip::junk_proposals_cost_no_signature_checks_and_faulty_gossip_mutes_its_peer
  - node::preverify::tests::a_muted_peer_is_ignored_for_a_minute_and_others_are_not
---

# D-146: Checks before work: a proposal's transactions are checked off the loop only once the block

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-10, from the E5.6 audit. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-107](D-107-checks-off-the-loop-transactions-from-clients-http-and.md), [D-141](D-141-batch-scope-verifier-verify-batch-default-one-by-one-answers.md).

## Options considered

Only what the log's own text states:

- An honest peer gossips only transactions it admitted, so a gossiped entry that does not decode or verify proves the peer faulty: that message is dropped, the peer's gossip is ignored for 60 s, and counters `gossip_bad_entries_total`, `gossip_peer_mutes_total` and `gossip_dropped_total` and a warning naming the peer record it Before, every Proposal message's entries were checked before anything looked at who sent it: one Byzantine validator could make every honest node spend about 0.

## Decision

Checks before work (E5.6 audit; refines D-107 and D-141): a proposal's transactions are checked off the loop only once the block tree has accepted the block (the view's leader, a valid signature, a known parent), started by the runtime. An honest peer gossips only transactions it admitted, so a gossiped entry that does not decode or verify proves the peer faulty: that message is dropped, the peer's gossip is ignored for 60 s, and counters `gossip_bad_entries_total`, `gossip_peer_mutes_total` and `gossip_dropped_total` and a warning naming the peer record it

## Consequences

Before, every Proposal message's entries were checked before anything looked at who sent it: one Byzantine validator could make every honest node spend about 0.42 s of CPU per 1.6 MiB message of junk entries, again for every resend (failures are not remembered). Gossip was bounded per peer (256 messages in flight) but never attributed. Blocks fetched by sync are not warmed; they are checked in one batch when they execute.

## Confirmation

Checked by:

- `node/tests/gossip::junk_proposals_cost_no_signature_checks_and_faulty_gossip_mutes_its_peer`
- `node::preverify::tests::a_muted_peer_is_ignored_for_a_minute_and_others_are_not`
