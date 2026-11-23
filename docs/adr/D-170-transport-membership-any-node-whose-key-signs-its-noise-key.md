---
id: D-170
title: Transport membership: any node whose key signs its Noise key for this chain may connect
status: accepted
date: 2026-11-22
deciders: [maintainer]
area: network
kind: code
refines: [D-75, D-77]
supersedes: []
superseded_by: []
enforced_by:
  - network/tests/transport::a_peer_without_an_address_is_reached_by_its_dial
  - network::transport::tests::the_lower_ids_dial_wins_and_newer_dials_replace
  - network/tests/transport::the_peer_table_is_bounded
  - node::runtime::tests::serve_budgets_are_per_peer_and_refill
---

# D-170: Transport membership: any node whose key signs its Noise key for this chain may connect

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-22, from E6.4, membership, checkpoints and followers. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-75](D-75-peer-authentication-noise-xx-25519-chachapoly-blake2s-snow.md), [D-77](D-77-delivery-ordered-tcp-sessions.md).

## Options considered

Not recorded when decided.

## Decision

Transport membership (E6.4; refines D-75, D-77): any node whose key signs its Noise key for this chain may connect, its ID derived from the key as validator IDs are; the node, not the transport, decides what counts: consensus messages only from the set of the epoch they name (the current one from the store, the next one from execution's pending set), sync and checkpoint requests from anyone within per-peer budgets (64 sync answers a second, bursts of 64; 4 checkpoint offers a minute, bursts of 2); every peer with a configured address is dialed, and when both of a pair dial, both keep the session the lower ID dialed (the higher waits up to a second first); peers are created as they connect, up to 256, evicting an idle one that only dialed in, and the epoch's validators are always admitted; broadcasts reach the current epoch's validators

## Consequences

Followers and joining validators need no change on the validators they use; sets change without restarting the transport, and strangers cost bounded work.

## Confirmation

Checked by:

- `network/tests/transport::a_peer_without_an_address_is_reached_by_its_dial`
- `network::transport::tests::the_lower_ids_dial_wins_and_newer_dials_replace`
- `network/tests/transport::the_peer_table_is_bounded`
- `node::runtime::tests::serve_budgets_are_per_peer_and_refill`
