---
id: D-75
title: Peer authentication: Noise XX_25519_ChaChaPoly_BLAKE2s (snow) with a per-node X25519
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: network
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - network/tests/transport::impostors_other_chains_and_wrong_dialers_are_refused
  - network::identity::tests::identities_verify_only_for_their_key_and_chain
  - network/tests/transport::a_mesh_delivers_every_message_in_order_from_authenticated_senders
---

# D-75: Peer authentication: Noise XX_25519_ChaChaPoly_BLAKE2s (snow) with a per-node X25519

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E4.1, the transport. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Peer authentication: Noise `XX_25519_ChaChaPoly_BLAKE2s` (`snow`) with a per-node X25519 network key; the prologue binds the protocol context. In the handshake each side sends its validator's Ed25519 consensus key and that key's signature over `(context, Noise static key)` under a new `NetworkIdentity` hash domain; only members of the validator set are accepted. The authenticated validator is the `from` of every inbound message

## Consequences

Encrypted, integrity-protected sessions; the consensus key never touches the session (remote signers still work); keys of another chain cannot connect.

## Confirmation

Checked by:

- `network/tests/transport::impostors_other_chains_and_wrong_dialers_are_refused`
- `network::identity::tests::identities_verify_only_for_their_key_and_chain`
- `network/tests/transport::a_mesh_delivers_every_message_in_order_from_authenticated_senders`
