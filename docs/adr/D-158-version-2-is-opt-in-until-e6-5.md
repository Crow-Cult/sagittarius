---
id: D-158
title: Version 2 is opt-in until E6.5
status: superseded
date: 2026-11-13
deciders: [maintainer]
area: types
kind: code
refines: []
supersedes: []
superseded_by: [D-174]
enforced_by:
  - review
---

# D-158: Version 2 is opt-in until E6.5

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-13, from E6.2, version 2. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged. It is superseded by [D-174](D-174-version-2-by-default-the-genesis-builder-and-sagittarius.md).

## Options considered

Only what the log's own text states:

- 5, when epochs run end to end Existing golden vectors, the M3 report's scenarios and the pinned fixture traces keep proving that version 0 and 1 chains work, and the default changes once instead of at every M6 epic.

## Decision

Version 2 is opt-in until E6.5 (E6.2): the genesis builder keeps version 0 for the key-value application and 1 for the exchange; `sagittarius-node genesis --protocol-version 2 [--epoch-length N]`, `scripts/devnet.py --protocol-version 2`, the simulator's `version` key and the version 2 tests select it; the default moves to 2 in E6.5, when epochs run end to end

## Consequences

Existing golden vectors, the M3 report's scenarios and the pinned fixture traces keep proving that version 0 and 1 chains work, and the default changes once instead of at every M6 epic.

## Confirmation

Review: no test, script or model checks this decision yet; a reviewer checks changes against the Decision above.
