---
id: D-177
title: State certificates in committed ranges
status: accepted
date: 2026-11-23
deciders: [maintainer]
area: protocol
kind: code
refines: [D-127, D-172]
supersedes: []
superseded_by: []
enforced_by:
  - node/tests/followers::a_follower_refuses_forged_certificates
  - node/tests/followers::a_checkpoint_in_a_later_epoch_is_proven_from_genesis
  - consensus/tests/certify::a_received_certificate_is_checked_against_the_own_root_once
---

# D-177: State certificates in committed ranges

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-23, from the E6.5 follow-up fixes. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It refines [D-127](D-127-state-certificates-after-executing-a-certified-height-each.md), [D-172](D-172-followers-a-node-whose-key-is-not-in-the-current-set-runs.md).

## Options considered

Not recorded when decided.

## Decision

State certificates in committed ranges (E6.5 follow-up; refines D-127, D-172): from version 2 a `SyncResponse` may end with the state certificates its server stores at certified heights from 50 below its first block to its last, in height order, within the response cap (absent exactly when there are none, so one encoding); a follower verifies each under its epoch's set, keeps it only for a block it finalized, compares it with its own root (a difference stops it, as for validators) and stores it, so followers answer `/certificate/{h}`, hold boundary proofs and serve checkpoint sync

## Consequences

Pull-based and consistent with the blocks a follower executes; the lookback covers certificates that formed after the follower took their heights.

## Confirmation

Checked by:

- `node/tests/followers::a_follower_refuses_forged_certificates`
- `node/tests/followers::a_checkpoint_in_a_later_epoch_is_proven_from_genesis`
- `consensus/tests/certify::a_received_certificate_is_checked_against_the_own_root_once`
