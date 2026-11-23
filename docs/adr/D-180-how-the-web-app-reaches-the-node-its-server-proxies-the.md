---
id: D-180
title: How the web app reaches the node: its server proxies the node's API on localhost
status: proposed
date: 2026-11-23
deciders: [maintainer]
area: web
kind: infrastructure
refines: [D-88]
supersedes: []
superseded_by: []
enforced_by:
  - review
---

# D-180: How the web app reaches the node: its server proxies the node's API on localhost

## Context and problem

How the web app reaches the node (W1.1); deadline: before W1.4. One of the three "Unresolved choices" of the [decision log](../decisions.md),
moved here as a `proposed` record in E7.2 (D-179). The web track (W1) decides it
in W1.1; until then this record holds the leaning, not a decision.

## Options considered

1. **The app's server proxies the node's API**, which stays on localhost (D-88), so the node needs no CORS setting.
2. **The browser calls the node's API directly**, which needs the API bound beyond localhost and a CORS policy on the node.

## Decision

Proposed, from the log: Open. Leaning: the app's server proxies the node's API, which stays on localhost (D-88), so the node needs no CORS setting.

## Consequences

Not recorded yet; W1.1 fills them in when the record is accepted or rejected.

## Confirmation

Review until W1 builds it; the record names its tests when it is accepted.
