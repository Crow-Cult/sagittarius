# M7 insertions for docs/planning.md (2026-11-13)

Four edits. Each says where it goes.

## 1. Roadmap table: add after the `| W1 | ...` row

| M7 | Architecture decision records and team workflow (after M6) | Not started | Every decision a checked ADR; CI enforces ADR integrity and references; code-visible decisions enforced automatically; advisory AI review calibrated; a new contributor completes the workflow from the docs alone |

## 2. Mermaid roadmap: add after `M6 -.-> W1`

    M6 --> M7[M7 ADRs and team workflow]

## 3. Next up: add after item 31

32. M7 after the M6 exit gate: ADRs and team workflow (E7.1 to E7.5 below). Its CI work
    absorbs item 1, CI as a required check.

## 4. New section: insert before `## Later` (after the W1 section's `---`)

## M7 — Architecture decision records and team workflow

Every decision becomes an architecture decision record (ADR) that a team can propose,
review, find by area and check automatically, and the repository gains the review rules and
tooling for more than one contributor. Runs after M6, so M6's decisions are migrated with the
rest. Decided 2026-11-13: MADR plus project front matter; every `D-xx` converted with its
number kept; enforcement by deterministic checks plus an advisory AI review. Owner: process
and tooling.

### E7.1 ADR format and process

- [ ] Template `docs/adr/template.md`: the MADR sections (context and problem, options
      considered, decision, consequences good and bad, confirmation) and front matter a script
      can check: `id`, `title`, `status`, `date`, `deciders`, `area`, `refines`, `supersedes`,
      `superseded_by`, and `enforced_by` (test paths, scripts, TLC configurations, or `review`).
- [ ] One status vocabulary: `proposed` (pull request open) → `accepted` (merged with the
      area's approvals) or `rejected`; `accepted` → `superseded` (by a new ADR, linked both
      ways) or `deprecated`. An accepted ADR's text never changes; only status and links do.
- [ ] Areas, each mapped to crates and docs: protocol, consensus, safety, pacemaker, crypto,
      types and encodings, storage, network, mempool, execution, order book, node and
      operations, simulator, tooling, process, web.
- [ ] When an ADR is required: signed or hashed bytes, encodings and protocol versions,
      consensus, safety or commit rules, storage formats, public APIs, new dependencies, crate
      boundaries, performance targets, and anything a reviewer asks to be recorded.
- [ ] The "Unresolved choices" table becomes `proposed` ADRs.

Done when: the format and process are themselves an accepted ADR, and one new decision has
gone through the full cycle.

### E7.2 Migrate every decision

- [ ] `scripts/adr/migrate.py`: one file per `D-xx` row, `docs/adr/D-xxx-<slug>.md`, number
      kept; the decision column becomes the decision, the rationale column the context and
      consequences; `refines`, `replaces` and `supersedes` in the text become links, ambiguous
      ones go on a review list; status `accepted` unless a later decision replaced it.
- [ ] A round-trip check that every word of every row is in its file.
- [ ] `docs/decisions.md` becomes a generated index, by area and by status.
- [ ] Area owners review their area's records and fill in options considered and
      consequences where the old row only implied them.

Done when: every `D-xx` exists as an ADR, the index is generated, and every area is reviewed.

### E7.3 Deterministic checks

- [ ] `scripts/check_adr.py` with `--self-test`: front matter schema, the status vocabulary,
      unique IDs, links consistent both ways, superseded records name their successor, every
      `D-xx` reference in code, tests and docs resolves to an ADR that is not rejected
      (deprecated or superseded: a warning naming the successor), the index up to date, and
      every `enforced_by` entry exists (tests resolved as `check_verification.py` does).
- [ ] Fitness functions: attach the existing checks to their ADRs (`check_core_deps.py`,
      `tools/vectors/gen.py --check`, the TLC configurations, `check_verification.py`) and add
      checks for decisions code can show: dependency direction between crates; no hash maps,
      floats, clocks or randomness in core crates; no `unsafe`.
- [ ] An enforcement report: the share of accepted ADRs enforced by tests, scripts or models,
      by area, against a target set in E7.1.

Done when: `check_adr.py` is a required CI check, and the report meets its target.

### E7.4 Advisory AI review

- [ ] On each pull request: changed files → areas → the accepted ADRs of those areas; a
      model reviews the diff against each and answers compliant, possible violation, or cannot
      tell from the code, with its reason, as a comment; never a required check.
- [ ] Scope, from Su et al., "Evaluating LLMs for Detecting Architectural Decision
      Violations" (arXiv 2602.07609): models were above 90 % accurate on decisions visible in
      code and weakest on infrastructure and deployment, intent-level and cross-module
      decisions, and on telling missing evidence from a violation. ADRs of those kinds are
      `review` in `enforced_by` and skipped; the model sees only the touched code and the ADR.
- [ ] Calibrate before enabling: a labelled sample from history (recorded negative controls
      and mutants, real fixes such as D-146 and D-148, clean pull requests), with precision
      and recall reported; flag only when two independent reviews agree, and send
      disagreements to a person.
- [ ] No keys or data directories in prompts; a cost limit per pull request.

Done when: the calibration report is published and the review runs on pull requests.

### E7.5 Team workflow

- [ ] `CONTRIBUTING.md`: branches, pull request size, commit messages, the routine
      verification list, and how to write an ADR.
- [ ] `CODEOWNERS` by area; changes to consensus, safety, crypto, encodings or storage formats
      need two approvals plus model, vector or crash-test evidence.
- [ ] A pull request template: ADRs touched, new or superseded, and the verification run.
- [ ] CI as a required check with branch protection on main (Next up item 1, open since E1.1).
- [ ] An architecture overview for onboarding: crates, data flow, and the ADR index by area.

Done when: a contributor new to the codebase opens and merges a pull request with a new ADR
using only these documents.

M7 exit gate: every decision is an ADR with valid front matter and links; `check_adr.py` is a
required CI check and passes; every `D-xx` reference resolves; every accepted ADR names what
enforces it, and the target share of code-visible decisions is enforced automatically; the
advisory review's precision and recall are published and it runs on pull requests; a new
contributor completes an ADR and a pull request from the documentation alone.

---
