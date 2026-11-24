---
id: D-194
title: The market screens poll with TanStack Query, chart with lightweight-charts, and show exact human units with their stamp
status: accepted
date: 2026-11-23
deciders: [maintainer]
area: web
kind: code
refines: [D-182, D-131, D-192]
supersedes: []
superseded_by: []
enforced_by:
  - web/sdk/test/units.test.ts
  - web/app/lib/market-data.test.ts
---

# D-194: The market screens poll with TanStack Query, chart with lightweight-charts, and show exact human units with their stamp

## Context and problem

W1.4 builds the first screens: the markets, a depth ladder, a trade tape and
a price chart from fills, each showing the height it reflects and the
highest certified height (D-131). The node speaks in ticks, lots and an
asset's smallest units; people read prices and sizes in whole units. The
shadcn registry the app's template uses was not reachable from the
environment that built them.

## Options considered

For layout: an overview and a page per market, or one terminal page. For
polling: TanStack Query, or a hand-written hook. For the chart:
lightweight-charts, a hand-drawn SVG line, or Recharts. For components:
written by hand in the template's conventions, added from the registry
first, or plain Tailwind.

## Decision

`/` lists every market (last price, bid, ask, spread, lot, fees);
`/markets/[id]` shows the chart, the depth ladder and the tape, and a
header with the last price and top of book. Reads go through
`@tanstack/react-query` 5.108.4 with D-182's polling; the data rules are
pure functions in `web/app/lib/market-data.ts` (tape merge, candles, top of
book, cumulative depth, the uncertified distance). The chart is
`lightweight-charts` 5.3.0: candles of 10 s, 1 min or 5 min from the fills
the tape holds, times in local time like the tape, with the library's
attribution shown as its licence asks. Every view that comes from an
order-book read shows its `height` and `certified` (with how far certified
trails). Prices and sizes are shown in whole units by `marketUnits` in the
SDK: exact `bigint` arithmetic, to the precision a tick or a lot can
express, rounded half up past it; the chart alone uses floating point. The
card, table, badge and skeleton components are hand-written in
`components/ui/` in the template's conventions (`cva`, `cn`, `data-slot`),
replaceable by `shadcn add` with the same names.

## Consequences

- Good: screens that update twice a second without the reads drifting
  apart; numbers that match the chain exactly; a chart traders recognize.
- Bad: two runtime dependencies in the app (TanStack Query, about 13 KB;
  lightweight-charts, about 45 KB); the chart shows only the fills the tape
  holds (1,000), not long history, until the node offers candles.

## Confirmation

`web/sdk/test/units.test.ts` (the vector market's prices and sizes,
amounts up to 2^64 - 1, rounding), `web/app/lib/market-data.test.ts`
(polling, tape, candles, book, stamp); screenshots of both pages, light,
dark and phone width, against a devnet driven by
`web/app/scripts/devnet-activity.ts`, with no console errors.
