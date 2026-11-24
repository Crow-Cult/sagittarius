---
id: D-191
title: The web track is one bun workspace in this repository, web/app and web/sdk, checked by its own CI job
status: accepted
date: 2026-11-23
deciders: [maintainer]
area: web
kind: infrastructure
refines: [D-179]
supersedes: []
superseded_by: []
enforced_by:
  - .github/workflows/web.yml
  - scripts/check_adr.py
---

# D-191: The web track is one bun workspace in this repository, web/app and web/sdk, checked by its own CI job

## Context and problem

W1 starts from a Next.js 16 template with shadcn/ui and bun (`next-app`),
created as its own git repository inside the root of this one, so neither
this repository nor its CI could see it. The planning (W1.1) puts the web
track under `web/`, an SDK beside the app, and a CI job beside the Rust one.
The SDK must match the node's encodings, which the golden vectors in
`crates/*/tests/vectors/` pin.

## Options considered

1. **One bun workspace in this repository**: `web/app` (the Next.js app)
   and `web/sdk` (`@sagittarius/sdk`), one lockfile at `web/`. The SDK's
   tests read the vector files directly.
2. **The app in its own repository**, only the SDK here: the app pins an SDK
   version, two repositories to keep in step, and the app's CI never meets
   the node.
3. **One package**, the SDK a folder of the app: simpler, but nothing else
   (a command-line tool, a bot) can use the SDK.

## Decision

Option 1. `next-app` moved to `web/app` (its nested `.git` set aside, its
files kept), the package renamed `@sagittarius/app`; `web/sdk` is
`@sagittarius/sdk`; `web/package.json` declares the workspace and
`web/bun.lock` is its only lockfile. `.github/workflows/web.yml` runs, with a
pinned bun, `bun install --frozen-lockfile`, the SDK's tests and type check,
and the app's type check, lint and production build; its job is a required
check (`.github/rulesets/main-checks.json`). `scripts/check_adr.py` reads
`D-xx` references in `web/` (outside `node_modules` and `.next`) and accepts
a web test file (`web/app/...` or `web/sdk/....test.ts`) in `enforced_by`.

## Consequences

- Good: the SDK cannot drift from the node unnoticed; one pull request can
  change an encoding, its vector and the client.
- Good: the frontend keeps its own toolchain (bun, Next.js, ESLint,
  Prettier) inside `web/`.
- Bad: contributors to the web track need bun as well as the Rust setup for
  the vectors' context; CI runs one more job.

## Confirmation

The `web` job in `.github/workflows/web.yml`; `scripts/check_adr.py` (its
self-test includes a missing web test file and a dangling reference in
`web/`).
