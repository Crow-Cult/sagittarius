---
id: D-127
title: State certificates: after executing a certified height, each validator signs StateStatement
status: accepted
date: 2026-11-07
deciders: [maintainer]
area: protocol
kind: code
refines: []
supersedes: [D-19]
superseded_by: []
enforced_by:
  - node/tests/certify::every_node_stores_the_same_certificates_of_its_own_roots
  - consensus/tests/certify::a_quorum_forms_once_and_a_different_own_root_is_divergence
  - types::state_cert::tests::votes_assemble_into_a_certificate_that_verifies
---

# D-127: State certificates: after executing a certified height, each validator signs StateStatement

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-07, from E5.4, state certificates. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It supersedes [D-19](D-19-no-state-root-in-mvp-block-headers.md).

## Options considered

Not recorded when decided.

## Decision

State certificates (resolves D-19 and the "State root semantics" open choice): after executing a certified height, each validator signs `StateStatement = context ‖ epoch ‖ height ‖ block_id ‖ commitment u8 ‖ state_root` under a new `StateSignature` domain and sends the vote to every validator; votes from a quorum of stake for one statement form a `StateCertificate` (the QC proof format), which every node assembles, stores, and serves. A node whose own root at a certified height differs from the certificate stops (its execution is not deterministic). Blocks, the vote rule, the reducer and the TLA+ model are unchanged

## Consequences

Execution is certified without slowing or changing consensus; a quorum of stake vouches for each root, so a light client or a syncing node can trust it like a QC. Votes are not journaled: signing two roots for one height is evidence of a broken executor, not a consensus safety risk.

## Confirmation

Checked by:

- `node/tests/certify::every_node_stores_the_same_certificates_of_its_own_roots`
- `consensus/tests/certify::a_quorum_forms_once_and_a_different_own_root_is_divergence`
- `types::state_cert::tests::votes_assemble_into_a_certificate_that_verifies`
