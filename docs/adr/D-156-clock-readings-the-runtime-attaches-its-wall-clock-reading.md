---
id: D-156
title: Clock readings: the runtime attaches its wall-clock reading to the two inputs that use one
status: accepted
date: 2026-11-13
deciders: [maintainer]
area: consensus
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - consensus/tests/timestamps::the_clock_never_goes_back_and_a_late_message_carries_the_newer_reading
---

# D-156: Clock readings: the runtime attaches its wall-clock reading to the two inputs that use one

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-13, from E6.2, version 2. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Not recorded when decided.

## Decision

Clock readings (E6.2): the runtime attaches its wall-clock reading to the two inputs that use one, `Message` (the vote rule) and `BatchReady` (the proposal's timestamp); the reducer keeps the highest reading; the simulator gives each node a signed clock skew

## Consequences

The reducer stays pure and replayable with no extra events, readings are fresh when used, and a clock stepped back does not move the reducer's clock back.

## Confirmation

Checked by:

- `consensus/tests/timestamps::the_clock_never_goes_back_and_a_late_message_carries_the_newer_reading`
