---
id: D-179
title: Decisions are ADRs with checkable front matter, one status lifecycle and fixed areas
status: accepted
date: 2026-11-23
deciders: [maintainer]
area: process
kind: intent
refines: []
supersedes: []
superseded_by: []
enforced_by:
  - scripts/check_adr.py
---

# D-179: Decisions are ADRs with checkable front matter, one status lifecycle and fixed areas

## Context and problem

The decision log (`docs/decisions.md`) holds 178 decisions in one table, each
squeezed into a decision and a rationale column. Options that were weighed,
consequences, and which tests enforce a decision are not recorded, or live in
`verification.md` and in people's heads. M7 (planning, E7.1) makes every
decision an architecture decision record (ADR) that a team can propose,
review, find by area and check with a script, keeping its `D-xx` number
(decided 2026-11-13: MADR plus project front matter). The scripts of this
repository use only the Python standard library, which cannot read YAML.

## Options considered

1. **Front matter as a YAML subset read by our own parser.** The usual `---`
   block that MADR tools and GitHub render, restricted to what a small,
   strict parser reads.
2. **TOML front matter**, read by the standard library's `tomllib`. Typed and
   standard, but not rendered by GitHub and not what MADR tooling expects.
3. **Full YAML with PyYAML.** Flexible, but adds a dependency to `scripts/`.

For the enforcement target: every code-visible decision enforced by a test,
script or model; a fixed share of all decisions; or a report without a target.
For `deciders`: a role, a personal handle, or nothing for migrated records.

## Decision

**Files.** One ADR per decision in `docs/adr/D-xx-<slug>.md`, from
`docs/adr/template.md`, with the MADR sections Context and problem, Options
considered, Decision, Consequences and Confirmation. Decisions keep their
numbers (D-01 to D-178 as written, new ones from D-179).

**Front matter** is a YAML subset: the file starts with `---`, the block ends
with `---`, and between them come exactly these keys, in this order, one per
line: `id`, `title`, `status`, `date`, `deciders`, `area`, `kind`, `refines`,
`supersedes`, `superseded_by`, `enforced_by`. A value is plain text without
quotes, comments or line breaks; a list is inline (`[a, b]`, `[]`) or a key
followed by lines `  - item`. `id` matches `D-` and digits and the file name;
`date` is `YYYY-MM-DD`; `deciders` are roles, not names (`maintainer`, later
the area owners of `CODEOWNERS`); `refines`, `supersedes` and `superseded_by`
list ADR IDs. The checker (E7.3, `scripts/check_adr.py`) refuses anything
else.

**Status.** `proposed` while its pull request is open; `accepted` when merged
with the area's approvals, or `rejected` when closed; an accepted ADR becomes
`superseded` (by a newer ADR, linked both ways through `supersedes` and
`superseded_by`) or `deprecated`. After acceptance only `status`,
`superseded_by` and `enforced_by` change; the text does not.

**Areas**, each owning crates and documents:

| Area | Owns |
| --- | --- |
| protocol | `docs/protocol.md`, `spec/tla/` |
| consensus | `crates/consensus` |
| safety | `crates/safety` |
| pacemaker | `crates/pacemaker` |
| crypto | `crates/crypto` |
| types | `crates/types`, `tools/vectors/` (encodings and golden vectors) |
| storage | `crates/storage` |
| network | `crates/network` |
| mempool | `crates/mempool` |
| execution | `crates/execution`, `crates/config` |
| orderbook | `crates/orderbook`, `docs/orderbook.md` |
| node | `crates/node`, `scripts/devnet.py`, `scripts/bench.py` |
| simulator | `crates/sim`, `crates/testkit` |
| tooling | `scripts/`, `tools/`, `.github/` (outside the paths above) |
| process | `docs/` (planning, decisions, verification), contribution rules |
| web | the W1 web app |

**Kind and enforcement.** `kind` is `code` (visible in code: encodings and
signed bytes, protocol versions, consensus, safety and commit rules, storage
formats, public APIs, dependencies, crate boundaries), `intent` (goals,
process, priorities) or `infrastructure` (deployment, CI, hosting).
`enforced_by` lists tests (`crate/file::test`, resolved as
`check_verification.py` resolves citations), scripts (`scripts/...`,
`tools/...`), TLC configurations (`spec/tla/*.cfg`), or `review`. The target
for E7.3's enforcement report: every accepted ADR of kind `code` names at
least one test, script or model and never only `review`; `intent` and
`infrastructure` ADRs may say `review` and are not given to the advisory AI
review (E7.4).

**When an ADR is required:** signed or hashed bytes, encodings and protocol
versions, consensus, safety or commit rules, storage formats, public APIs, new
dependencies, crate boundaries, performance targets, and anything a reviewer
asks to be recorded. The "Unresolved choices" of the log become `proposed`
ADRs.

## Consequences

- Good: each decision has room for its options and consequences; a script can
  check every record, its links and what enforces it; reviewers find decisions
  by area; the tooling stays standard-library Python.
- Good: a decision that code can show cannot rest on review alone.
- Bad: the subset is stricter than YAML; a valid YAML file that uses quotes,
  comments or nested maps is refused and must be rewritten.
- Bad: 178 records to migrate (E7.2), and their `kind` and `enforced_by` to
  fill in by area review.

## Confirmation

Until `scripts/check_adr.py` exists (E7.3), review: a reviewer checks new ADRs
against the template and this record. Once it exists, it enforces the front
matter, the status vocabulary and links, and the enforcement target above,
and is added to `enforced_by` here.
