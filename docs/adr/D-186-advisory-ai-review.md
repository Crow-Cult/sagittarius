---
id: D-186
title: An advisory model review on pull requests, flagging only when two reviews agree
status: proposed
date: 2026-11-23
deciders: [maintainer]
area: tooling
kind: infrastructure
refines: [D-179]
supersedes: []
superseded_by: []
enforced_by:
  - scripts/adr_review.py
  - .github/workflows/adr-review.yml
---

# D-186: An advisory model review on pull requests, flagging only when two reviews agree

## Context and problem

M7 (E7.4) adds a model review of pull requests against the decisions they
touch. Su et al., "Evaluating LLMs for Detecting Architectural Decision
Violations" (arXiv 2602.07609), found models above 90 % accurate on decisions
visible in code and weakest on infrastructure, intent-level and cross-module
decisions, and on telling missing evidence from a violation. The review must
therefore be advice, scoped to code-visible decisions, measured before it is
switched on, and safe with secrets and cost.

## Options considered

1. **A standard-library script and a workflow** that call the Messages API
   with a prompt built from the ADR and the governed part of the diff, and
   post one comment. Deterministic selection, testable offline, the same
   script for calibration and pull requests.
2. **Anthropic's Claude Code GitHub Action**: less code, but the agent
   explores the repository itself, and calibration is a separate path.
3. **A local tool only**: no secret in GitHub, but not on pull requests.

For agreement: two prompts to one model, two models, or one review. For the
model: a fixed ID in code, or configuration.

## Decision

`scripts/adr_review.py` selects the accepted ADRs of kind `code` whose area
owns a changed file or whose `enforced_by` lies in a changed crate, best
matches first (a changed file the ADR names, then its crates, then its area).
For each, the model sees only the ADR's Decision, its checks, and the diff of
the files it governs, twice: asked whether the change complies, and, with the
parts in the other order, asked to find the lines that break it. A change is
flagged as a possible violation only when both reviews say so; a disagreement
is sent to a person. At most 12 ADRs and about 60,000 input tokens per pull
request; the rest are listed as skipped. Files that look like keys, secrets
or data directories never reach the model, and no key is ever put in a
prompt. The model ID is the repository variable `ADR_REVIEW_MODEL`, with no
default; the key is the secret `ANTHROPIC_API_KEY`. The workflow
`.github/workflows/adr-review.yml` posts or updates one comment, never fails
the pull request, skips forks, and runs only once `ADR_REVIEW_ENABLED` is
`true`, which follows a calibration on the labelled sample
(`tools/adr_review/cases.py`, `--calibrate`, published in
`docs/adr/review-calibration.md`).

## Consequences

- Good: advice on every pull request about the decisions it touches, with
  its precision and recall known before anyone relies on it.
- Good: the strict agreement rule trades recall for precision, where the
  study says models are weakest.
- Bad: a cost per pull request, a key to keep, and a calibration to repeat
  when the model or the prompts change.
- Bad: the model sees no context beyond the governed diff, so cross-module
  violations go unseen by design.

## Confirmation

`scripts/adr_review.py --self-test` in CI (selection, budgets, secret
filtering, verdict rules, and that every case of the sample applies to the
current tree); the calibration report for the model in use.
