<!--
Title: `<area>: <summary>` with one of the areas of docs/overview.md, at most
72 characters, no closing full stop. It becomes the commit subject, and this
description the commit body. See CONTRIBUTING.md.
-->

## What and why

<!-- What changes, and why; link the planning item or the issue. -->

## Verification

<!-- Tick what you ran on the last commit (CONTRIBUTING.md, "Routine verification"). -->

- [ ] `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`
- [ ] `python3 scripts/check_adr.py`, `python3 scripts/check_verification.py`, `python3 scripts/check_core_deps.py`
- [ ] Vectors, if encodings changed: `python3 tools/vectors/gen.py --check`
- [ ] Simulator or devnet, if consensus, sync or the node changed: `cargo run -p sagittarius-sim --release -- all`, `python3 scripts/devnet.py`
- [ ] TLC, if `spec/tla/` or a safety rule changed: `spec/tla/run.sh <configuration>`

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
