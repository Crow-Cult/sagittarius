---
id: D-196
title: The web app is tested end to end against a devnet in a required check, held to WCAG 2.1 AA by axe, and its components with Testing Library
status: accepted
date: 2026-11-23
deciders: [maintainer]
area: web
kind: infrastructure
refines: [D-191, D-181, D-195]
supersedes: []
superseded_by: []
enforced_by:
  - .github/workflows/web.yml
  - web/e2e/tests/trade.spec.ts
  - web/e2e/tests/restart.spec.ts
  - web/e2e/tests/a11y.spec.ts
  - web/app/components/trade/order-form.test.tsx
---

# D-196: The web app is tested end to end against a devnet in a required check, held to WCAG 2.1 AA by axe, and its components with Testing Library

## Context and problem

W1.6 closes W1: on the devnet a user creates a key, gets funds, places and
cancels orders, and sees fills and balances agree with every node. Until
now that was checked by hand-run scripts (W1.3 to W1.5). The plan asks for
end-to-end tests with two browsers and a validator restart, an
accessibility check of every screen, and component tests. A test against a
devnet needs the node built in release, four validators, the built app and
a browser.

## Options considered

For the end-to-end tests: `@playwright/test` in its own workspace package
with a required CI job on every pull request; the same suite on pushes to
`main` and on demand only; bun scripts run by hand. For the restart: the
validator the app's server reads from; another validator; both. For
accessibility: axe with the WCAG 2.0 and 2.1 A and AA rules and no
violations, plus a keyboard-only path; axe failing only on serious and
critical violations; a manual checklist. For components: Testing Library
with happy-dom under `bun test`; the end-to-end suite alone; Playwright
component testing.

## Decision

**End to end.** `web/e2e` is a workspace package with `@playwright/test`
(Chromium). Its global setup starts four validators with
`scripts/devnet.py --serve FILE`, which writes each node's API, process,
command and log, and then the built app with `next start`, reading from the
first validator, with the devnet's genesis and faucet key. The tests share
them and run one at a time without retries: the faucet allows five mints an
hour per address, and a retry would hide a flaky test.

- *Two browsers trade*: two keys made in two browsers and funded by the
  faucet; one rests an ask, the other takes it; both see the fill; the fill,
  its fees and both balances agree to the unit on every node and with the
  account pages.
- *The app's node restarts*: it is killed with SIGKILL while an order is on
  its way and started again with its own command. The screens say the node
  is not answering and recover; the order ends placed or lost, never twice;
  the next order goes through; every node agrees on the orders and the
  nonce. Then a loss made certain: with two of the four validators paused
  (SIGSTOP) nothing commits while the app's node restarts and forgets an
  order, which is lost and settled by the empty transaction that fills its
  nonce (D-195), either way checked against every node.
- *The W1.3 smoke test* runs on the same devnet, in its own process and
  through the app.

`.github/workflows/web.yml` runs it as the job *web end-to-end and
accessibility (W1.6, D-196)* on every pull request, a required check, with
the toolchain `ci.yml` pins and the Rust cache; on failure it keeps traces
and screenshots for 14 days.

**Accessibility.** `@axe-core/playwright` with the tags `wcag2a`, `wcag2aa`,
`wcag21a` and `wcag21aa` on every screen (markets, a market, the account,
an unknown market), light and dark, without a key, with a key, with the
order form refusing an entry, while the node is down, and with a book, a
tape, a chart and orders in place: any violation fails. A keyboard-only
test creates a key, funds it, finds the market and places an order with Tab,
Enter, typing and the arrow keys.

**Components.** `@testing-library/react` with happy-dom under `bun test`,
in a second run of `bun run --cwd app test` with `test/dom.ts` preloaded:
the app's data hooks are replaced by fakes, and happy-dom's `fetch` does
not reach the proxy and faucet tests. The order form, the account's orders
and the account panel.

## Consequences

- Good: the done-when of W1 is checked on every pull request, against real
  validators and the production build, including a crash.
- Good: the first runs found what the hand-run checks had missed. A lost
  transaction wedged the account behind its nonce gap (D-195 amended: its
  nonce is filled), and the wallet did not redraw entries a resync settled.
  The destructive colour, the primary button's hover and the up and down
  price colours failed contrast, now changed in the theme; and the order
  form's refusals read "Enter a price is a multiple of 0.01".
- Bad: the job builds the node in release and installs a browser: several
  minutes per pull request, less with the Rust cache.
- Bad: the faucet's five mints an hour per address bound the suite to five
  funded keys per run (it uses four).
- Bad: axe checks what can be computed; it does not replace a person with a
  screen reader.

## Confirmation

`web/e2e/tests/trade.spec.ts`, `restart.spec.ts`, `a11y.spec.ts` and
`smoke.spec.ts` pass against a four-validator devnet through `next start`
(2026-11-23), repeated three times; deliberate faults in the app and in the
tests' own checks are caught (docs/verification.md, W1.6).
`web/app/components/**/*.test.tsx`: 12 tests. `scripts/check_adr.py` fails
when the job is not a required check or its toolchain differs from
`rust-toolchain.toml`.
