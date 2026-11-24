# Contributing to Sagittarius

This guide covers the whole path from a fresh clone to a merged pull request,
including a new decision record. Start with the [overview](docs/overview.md):
the crates, how a transaction becomes a committed trade, and which decisions
govern each area. The rules here are decided in
[D-187](docs/adr/D-187-team-workflow.md); decision records themselves in
[D-179](docs/adr/D-179-adr-format-and-process.md).

## Setup

- Rust through `rustup`. `rust-toolchain.toml` pins CI's exact toolchain
  (D-189), so the first `cargo` command in the checkout installs it with
  `rustfmt` and `clippy`. If your machine cannot download it, override it
  (`cargo +stable ...`) and say so in your pull request: lints differ between
  releases.
- Python 3.10 or later. The scripts use the standard library only; the
  independent vector generator needs `pip install -r tools/vectors/requirements.txt`.
- `cargo-mutants` for mutation testing:
  `cargo +stable install cargo-mutants --version 27.1.0 --locked`.
- bun 1.4.4 for the web track (`web/`, D-191): `cd web && bun install`.
- Java 11 or later, only for the TLC model checker (`spec/tla/run.sh`
  downloads a pinned jar).

Check the setup with `cargo test --workspace --locked` (about ten minutes the
first time) and `python3 scripts/check_adr.py`. To run a devnet and the web app
and use them, follow [docs/running.md](docs/running.md).

## Branches

One branch per change, `<area>/<topic>`, from an up-to-date `main`: for
example `mempool/expire-by-height` or `process/contributing`. The areas are
the sixteen of D-179, listed with their paths in the
[overview](docs/overview.md#areas-owners-and-decisions). Push the branch and
open a pull request; `main` accepts nothing else, not even from maintainers.

## Pull request size

One planning task, one fix, or one decision per pull request. Aim for under
about 400 changed lines, not counting generated files (vectors, recorded
traces, the decision index, `docs/adr/enforcement.md`). Split mechanical
changes (renames, re-recorded traces, formatting) from changes in behaviour,
so a reviewer can read the second without wading through the first. A change
that cannot be split says why in its description.

## Titles and commit messages

Pull requests are squash-merged, so the pull request becomes one commit:

- **Title** → the commit's subject: `<area>: <summary>`, imperative, at most
  72 characters, no closing full stop. `consensus: refuse votes from a halted
  epoch`, `tooling: check CODEOWNERS in CI`.
- **Description** → the commit's body. Fill in the
  [template](.github/pull_request_template.md) and end with one trailer line
  per decision record the pull request adds or changes:

  ```
  Decision: D-187
  ```

Commits on the branch can be as small and messy as you like; only the title
and description reach `main`. The *pull request form* check enforces the
title, the trailers and the evidence. Run it before you open the pull
request, with the title and the description you will paste (after
committing):

```sh
python3 scripts/review_gate.py local --title "node: refuse a flag given twice" --body-file pr.md
```

## Routine verification

Run what applies on the last commit before asking for review, and list it in
the template's *Verification* section: what you ran, and what you skipped and
why. A skipped step with a reason is a fine answer; a claim for a step that
did not run is not. CI runs groups 1 to 5 and the devnet on every push, so a
skip there is caught; the benchmark, TLC and mutants are yours.

1. **Always**:
   `cargo fmt --all --check`,
   `cargo clippy --workspace --all-targets --locked -- -D warnings`,
   `cargo test --workspace --locked`.
2. **Checks on the decisions and docs**:
   `python3 scripts/check_adr.py` (records, references, enforcement, the crate
   graph, core determinism, the team files),
   `python3 scripts/check_verification.py` (every test `docs/verification.md`
   cites exists), `python3 scripts/check_core_deps.py`.
3. **Simulator report**, when the change reaches the consensus crates,
   `types` or the simulator: `cargo run -p sagittarius-sim --release --locked -- all --check docs/m3-acceptance.md`.
   A change to how a message prints (`Debug`) re-records traces; regenerate
   the report with the same binary and say so in the description.
4. **Encodings** (signed or hashed bytes, messages, state elements):
   `python3 tools/vectors/gen.py --check`, the independent vectors, and
   `cd web && bun run --cwd sdk test`, the TypeScript SDK against them
   (D-192): an encoding changes in the Rust code, `gen.py` and the SDK
   together.
5. **The web track** (`web/`): `bun run --cwd sdk test`, `bun run --cwd sdk
   typecheck`, and `bun run --cwd app test`, `typecheck`, `lint` and
   `build`, all from `web/`, as CI's `web` job does. A change to the proxy
   or the SDK's client also runs the devnet smoke test:
   `python3 scripts/devnet.py --keep --dir /tmp/devnet`, then from
   `web/app`, `bun scripts/devnet-smoke.ts --node HOST:PORT --dir /tmp/devnet`.
   For the screens, `bun scripts/devnet-activity.ts --node HOST:PORT --dir
   /tmp/devnet` trades on the devnet while `bun run dev` shows it; for keys,
   the faucet and orders, start the app with `SAGITTARIUS_GENESIS=/tmp/devnet/genesis.hex`
   and `SAGITTARIUS_FAUCET_KEY_FILE=/tmp/devnet/client/consensus.key`. After
   `bun run build`, `bun run --cwd app check-bundle` checks that no faucet
   code reached the browser (D-181). A change to the app or the SDK also
   runs the end-to-end and accessibility suite (D-196), as CI's `e2e` job
   does: `cargo build --release -p sagittarius-node`, `bun run --cwd app
   build`, `bunx playwright install chromium` once in `web/e2e`, then
   `bun run --cwd e2e e2e` from `web/` (about two minutes; it starts its own
   devnet and app; `SAGITTARIUS_E2E_KEEP=1` keeps their logs).
6. **Consensus, sync or the node's runtime** (not its command line alone):
   `python3 scripts/devnet.py` (four validators with a killed and restarted
   node, a few minutes), and `python3 scripts/bench.py` when performance
   could change ([baseline](docs/m4-baseline.md)).
7. **Consensus, safety or the protocol**: the TLC negative controls and
   witnesses, about 30 seconds: `spec/tla/run.sh nolock broken witness_commit
   witness_fork epochs_nocommit epochs_notruncate witness_epoch_commit
   witness_suffix`. When `spec/tla/` changes, the full set (`spec/tla/run.sh`,
   3 to 4 hours on two cores; CI also runs it nightly).
8. **New logic**: `cargo mutants` on the files you changed. Each surviving
   mutant gets a test, or a sentence in the description on why it is
   equivalent.

A new test that a decision depends on goes in the decision's `enforced_by`,
and a new behaviour in [`docs/verification.md`](docs/verification.md). Both
cite tests the same way: `crate/tests/file::test` for an integration test
(`node/tests/cli::bad_usage_exits_with_two`), `crate/src/module::test` for a
unit test (`node/src/config::name`); `scripts/check_verification.py` resolves
each to the file that holds it.

`scripts/check_adr.py` ends with a count of warnings: references to decisions
that a later one superseded, kept where they are history. New text cites the
successor; `--warnings` lists them.

## Decision records

### When a record is required

Signed or hashed bytes, encodings and protocol versions; consensus, safety
or commit rules; storage formats; public APIs, which include the
`sagittarius-node` command line, the HTTP endpoints and the configuration
files; new dependencies; crate boundaries; performance targets; and anything a
reviewer asks to be recorded (D-179). When in doubt, write one: a short record costs less than a
rediscovered argument.

### Writing one

1. Copy [`docs/adr/template.md`](docs/adr/template.md) to
   `docs/adr/D-NNN-<slug>.md`, with the next free number (the highest in
   [`docs/decisions.md`](docs/decisions.md) plus one) and a slug of three to
   six words of the title, lowercase, joined by hyphens
   (`D-189-rust-toolchain-file-pins-ci-toolchain.md`). Two open pull requests
   can take the same number; the second to merge renumbers.
2. Fill in the front matter. Keys stay in the template's order, one per line,
   without quotes or comments. `status` as in [Accepting it](#accepting-it);
   `deciders: [maintainer]`;
   `area`, one of the sixteen; `kind`: `code` when the code can show whether
   a change follows it, `intent` for a direction, `infrastructure` for CI,
   hosting and settings; `refines` and `supersedes` name earlier records.
3. Fill in every section. *Options considered* names what was rejected and
   why; *Decision* is written so a reviewer can tell from a diff whether a
   change follows it; *Confirmation* says what checks it.
4. `enforced_by` lists what checks it: tests (cited as above), scripts, TLC
   configurations, or configuration files a tool enforces (D-183). An
   accepted record of kind `code` needs more than `review`.
5. Superseding a record: name it in `supersedes`, and in the old record set
   `status: superseded` and `superseded_by` (the only edits an accepted
   record allows, besides `enforced_by`).
6. Regenerate and check: `python3 scripts/adr/regen.py` rewrites the index
   in `docs/decisions.md`, `docs/adr/enforcement.md`, `.github/CODEOWNERS`
   and the map in `docs/overview.md`, then runs every check. When a rebase or
   an update from `main` conflicts in one of these files, take either side and
   run it again.

7. Add the `Decision: D-NNN` trailer to the pull request description.

### Accepting it

`main` tells the truth about every record (D-187):

- A pull request that **implements** its decision writes `status: accepted`
  from its first commit. Approvals count only for the last commit, so the
  approvals that merge it accept the record as merged. Closing the pull
  request rejects it, and it never reaches `main`.
- A decision that is **left open** on purpose (waiting for evidence, or not
  built yet) merges as `proposed`, and a later pull request accepts it:
  D-186 waits on its calibration.
- A rejection worth remembering merges as `rejected`, so nobody proposes it
  again without new arguments.

## Review

- **Owners.** [`.github/CODEOWNERS`](.github/CODEOWNERS), generated from the
  areas, asks the owners for review. Every pull request needs one owner's
  approval of its last push, and resolved threads.
- **Evidence.** A change to consensus, safety, crypto,
  encodings or storage formats (the paths are listed in the
  [overview](docs/overview.md#two-approvals-and-evidence)) needs two
  approvals of its last commit from people other than the author, and an
  `## Evidence` section listing, in backticks, what shows it is right: a TLC
  configuration (`spec/tla/equal.cfg`), the vectors
  (`tools/vectors/gen.py --check`) or a vector's name, or a test
  (`storage/tests/crash::name`). The *pull request form* check fails when an
  item does not exist; *two approvals* fails until the second approval.
- **Advisory review.** Once enabled (D-186), a model comments on the
  decisions the change may break. It never blocks; a reviewer decides.
- **The gate's verdict** is in the checks of the pull request, and
  `scripts/review_gate.py local` gives the same verdict on the form before
  you push.
- **One maintainer.** While `@Crow-Cult/maintainers` has one member, nobody
  else can approve. The maintainer merges through the administrator bypass of
  the *main: reviews* ruleset, which GitHub records, and writes `Bypass: sole
  maintainer` in the description. CI and the form are in *main: checks*,
  which has no bypass.

## For maintainers

- **Branch protection** is code: `.github/rulesets/` holds the two rulesets
  and the merge settings. `python3 scripts/rulesets.py --apply` creates or
  updates them (GitHub CLI, signed in as an administrator); `--check`
  compares GitHub with the files. A renamed CI job fails
  `scripts/check_adr.py` until the ruleset names it.
- **Owners** are `OWNERS` in `scripts/adr/adr.py`. To hand an area to a new
  team, change its entry and run `python3 scripts/adr/regen.py`.
- **The toolchain** is upgraded in one pull request that changes
  `rust-toolchain.toml` and `RUST_TOOLCHAIN` in `ci.yml` together
  (`scripts/check_adr.py` fails while they differ).
- **The advisory review** needs the secret `ANTHROPIC_API_KEY`, the variable
  `ADR_REVIEW_MODEL`, and `ADR_REVIEW_ENABLED=true` after calibration
  (`scripts/adr_review.py --calibrate`).
