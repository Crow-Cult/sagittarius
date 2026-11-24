---
id: D-201
title: The exchange is Fathom on the Sagittarius network, dressed in Deep Ocean & Ice, dark by default, and claims only what is true today
status: accepted
date: 2026-11-24
deciders: [maintainer]
area: web
kind: code
refines: [D-194, D-196]
supersedes: []
superseded_by: []
enforced_by:
  - web/e2e/tests/a11y.spec.ts
  - web/e2e/tests/landing.spec.ts
---

# D-201: The exchange is Fathom on the Sagittarius network, dressed in Deep Ocean & Ice, dark by default, and claims only what is true today

## Context and problem

The maintainer's brand questionnaire (2026-11-24) names the exchange Fathom
and the project and Layer 1 network Sagittarius; describes the personality
as wise, trustworthy and futuristic and the voice as calm, precise,
approachable and wise; sets the palette Deep Ocean & Ice (deep ocean
`#071820`, dark teal panels `#102A35`, ice white `#EAF7FA` text and prices,
blue-gray `#A3BEC8` labels, ice blue `#78D7F5` for cursors and selection);
and puts privacy and access without identity documents first. The web app
said Sagittarius everywhere and opened in a light theme with a teal primary.
D-196 holds every screen to WCAG 2.1 AA.

## Options considered

For names: Fathom for the app and Sagittarius for the network; Sagittarius
everywhere for now; the landing as Sagittarius and the app as Fathom. For
the theme: the palette as the dark theme and the default, with a derived
light theme; dark only; the landing only. For claims: only what is true on
the devnet today; the questionnaire's pitch of zero-KYC, private trading.

## Decision

The web app is Fathom: its header, its titles (`%s · Fathom`) and the
landing's hero ("Fathom is a spot exchange on Sagittarius"); Sagittarius
names the chain, the devnet, the code and the project. The repository,
crates, key file format and records keep Sagittarius.

The dark theme is Deep Ocean & Ice with the questionnaire's values; ice blue
is the primary (deep ocean text on it, 11.1:1), the selection and the
chart's cursor. Destructive red is `#FFAAA7` in dark, so its button keeps
4.8:1 on its hover tint. Dark is the default for a first visit; a light
theme derived from it (ice white background, white panels, deep ocean
text, blue-gray `#3D5C68` labels, ocean blue `#0A6383` primary) stays one
key away (`d`). Every text pair meets WCAG 2.1 AA in both.

Copy follows the voice: plain, calm, and specific. It claims what is true
today: no identity documents to start, the key made and kept in the
browser, every screen showing how far the validators have confirmed it, a
receipt for every order, cancellations before new orders within a block.
It says plainly that trades are public on the chain under a pseudonymous
account and that devnet assets have no value; privacy and access without
identity documents are stated as the direction, and nothing is said about
where trading is legal.

## Consequences

- Good: the app and the landing look and sound like the brand the
  maintainer described, at AA contrast with room to spare in dark.
- Good: nothing on the page overstates what a public devnet provides.
- Bad: two names to explain; the landing does it in its first sentence.
- Bad: the light theme cannot use ice blue for text (1.6:1 on white); it
  uses ocean blue instead.

## Confirmation

`web/e2e/tests/landing.spec.ts`: a first visit opens dark, the title and the
devnet note. `web/e2e/tests/a11y.spec.ts` and `trade.spec.ts`: every screen,
with and without data, in both themes, checked to be in the theme scanned.
Deliberate faults caught: the default theme following the system, and the
light theme's labels at `#7D97A1`.
