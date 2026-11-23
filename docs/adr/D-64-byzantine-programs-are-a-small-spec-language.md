---
id: D-64
title: Byzantine programs are a small spec language
status: accepted
date: 2026-11-04
deciders: [maintainer]
area: simulator
kind: code
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - sim::scenarios::byzantine::tests::programs_round_trip_through_text
  - sim/tests/byzantine::byzantine_fixtures_declare_twins_and_programs
  - sim/tests/byzantine::an_honest_node_cannot_be_given_a_program
---

# D-64: Byzantine programs are a small spec language

## Context and problem

Recorded in the [decision log](../decisions.md) on 2026-11-04, from E3.1 to E3.4. Migrated in E7.2 (D-179): the decision and consequence are the log's text, unchanged.

## Options considered

Only what the log's own text states:

- undecodable results are dropped, as a transport would), and `impersonate`, applied left to right.

## Decision

Byzantine programs are a small spec language: `silent`, `withhold=kinds`, `delay=kinds:ms`, `split=nodes` (proposals reach only these), `replay=‰`, `corrupt=‰` (flip one bit of the encoding; undecodable results are dropped, as a transport would), and `impersonate`, applied left to right. Fixtures declare `twins = v,...`, `byzantine.N = program`, and `timing = Δ,base,cap`

## Consequences

Byzantine runs replay from fixtures and read clearly in reports; E3.5 can shrink programs word by word.

## Confirmation

Checked by:

- `sim::scenarios::byzantine::tests::programs_round_trip_through_text`
- `sim/tests/byzantine::byzantine_fixtures_declare_twins_and_programs`
- `sim/tests/byzantine::an_honest_node_cannot_be_given_a_program`
