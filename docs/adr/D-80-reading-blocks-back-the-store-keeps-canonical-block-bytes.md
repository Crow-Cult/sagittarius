---
id: D-80
title: Reading blocks back: the store keeps canonical block bytes and rebuilds ValidatedBlocks by
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: storage
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - storage/tests/store::flipped_bits_never_yield_other_blocks
  - types::block::tests::the_anchor_vouches_for_the_certificates_below_it
  - types::block::tests::an_anchored_chain_must_link_and_end_at_its_anchor
---

# D-80: Reading blocks back: the store keeps canonical block bytes and rebuilds ValidatedBlocks by

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E4.2, storage. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Only what the log's own text states:

- no constructor bypasses verification, and serving a 64-block range costs two QC checks instead of 64.

## Decision

Reading blocks back: the store keeps canonical block bytes and rebuilds `ValidatedBlock`s by anchoring, not by trusting the disk. A new `types` constructor takes blocks in ascending height and a verified certificate for the last one, checks that each block's ID is recomputed from its bytes, that each `parent_id` and justify certify the block before it, and that payloads match their hashes, and only then returns them as validated. A finalized range is anchored by its batch's commit proof (D-65); signatures are verified once per range

## Consequences

Every block below a verified QC is authenticated by its hash chain, since a certified block was fully validated by an honest quorum; no constructor bypasses verification, and serving a 64-block range costs two QC checks instead of 64.

## Confirmation

Checked by:

- `storage/tests/store::flipped_bits_never_yield_other_blocks`
- `types::block::tests::the_anchor_vouches_for_the_certificates_below_it`
- `types::block::tests::an_anchored_chain_must_link_and_end_at_its_anchor`
