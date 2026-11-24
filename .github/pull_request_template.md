<!--
Title: `<area>: <summary>` with one of the areas of docs/overview.md, at most
72 characters, no closing full stop. It becomes the commit subject, and this
description the commit body. See CONTRIBUTING.md.
-->

## What and why

<!-- What changes, and why; link the planning item or the issue. -->

## Verification

<!--
What you ran on the last commit, by the groups of CONTRIBUTING.md
("Routine verification"), and what you skipped and why. Also the local
form check: python3 scripts/review_gate.py local --title "..." --body-file pr.md
-->

Ran:

Skipped, and why:

## Evidence

<!--
Required when the change touches consensus, safety, crypto, encodings or
storage formats (the review gate lists the paths). One line per item, in
backticks: a TLC configuration (`spec/tla/equal.cfg`), the vectors
(`tools/vectors/gen.py --check`) or a vector's name, or a test cited as in
docs/verification.md (`storage/tests/crash::name`). Otherwise delete this
section.
-->

## Decisions

<!--
One trailer line per decision record this pull request adds or changes,
e.g. Decision: D-187 (outside this comment). Keep this section last: the
trailers end the squash commit. Delete it if there are none.
-->
