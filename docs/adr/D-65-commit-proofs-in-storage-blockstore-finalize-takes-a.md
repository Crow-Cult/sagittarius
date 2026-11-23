---
id: D-65
title: Commit proofs in storage: BlockStore::finalize takes a CommitProof
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: storage
kind: code
refines: [D-60]
supersedes: []
superseded_by: []
enforced_by:
  - testkit/tests/mocks::store_finalizes_atomically_and_prunes_forks
  - testkit/tests/mocks::commit_proofs_check_every_link
  - storage/tests/store::the_store_keeps_the_block_store_contract_across_reopening
---

# D-65: Commit proofs in storage: BlockStore::finalize takes a CommitProof

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from the D-60 design and the timeout fix. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-60](D-60-lagging-catch-up-in-m3-when-a-node-sees-certificates-beyond.md).

## Options considered

Not recorded when decided.

## Decision

Commit proofs in storage (D-60): `BlockStore::finalize` takes a `CommitProof` (the tip's QC, the tip's child block, and the child's QC in the next view, per C1), and `commit_proof(height)` returns it for each batch tip

## Consequences

The store can prove any finalized range it serves; M4's durable store implements the same contract.

## Confirmation

Checked by:

- `testkit/tests/mocks::store_finalizes_atomically_and_prunes_forks`
- `testkit/tests/mocks::commit_proofs_check_every_link`
- `storage/tests/store::the_store_keeps_the_block_store_contract_across_reopening`
