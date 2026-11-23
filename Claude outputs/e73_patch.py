import sys
from pathlib import Path
root = Path(sys.argv[1])
def patch(rel, pairs):
    p = root / rel; s = p.read_text()
    for a, b in pairs:
        assert s.count(a) == 1, (rel, a[:70]); s = s.replace(a, b)
    p.write_text(s); print("patched", rel)
patch("docs/planning.md", [
("""- [ ] `scripts/check_adr.py` with `--self-test`: front matter schema,""","""- [x] `scripts/check_adr.py` with `--self-test`: front matter schema,"""),
("""- [ ] Fitness functions: attach the existing checks to their ADRs""","""- [x] Fitness functions: attach the existing checks to their ADRs"""),
("""- [ ] An enforcement report: the share of accepted ADRs enforced by tests, scripts or models,""","""- [x] An enforcement report: the share of accepted ADRs enforced by tests, scripts or models,"""),
("""Done when: `check_adr.py` is a required CI check, and the report meets its target.
""","""Done when: `check_adr.py` is a required CI check, and the report meets its target.
Done (2026-11-23) except making it required, which is branch protection (E7.5):
`scripts/check_adr.py` runs in CI (job `adr`) with a 12-fault `--self-test`; it checks the
records and their links, every `D-xx` reference in code, tests, scripts and docs (superseded
ones are warnings), `enforced_by` (tests as `check_verification.py` resolves them, scripts,
TLC configurations, configuration files per [D-183](adr/D-183-enforced-by-may-name-checked-configuration-files.md)),
the index, and [`docs/adr/enforcement.md`](adr/enforcement.md): all 159 accepted `code`
records are enforced (target met). New, `proposed`:
[D-184](adr/D-184-workspace-crate-dependencies.md), allowed edges between workspace crates,
each citing its decision (closes D-07); [D-185](adr/D-185-core-crates-stay-deterministic.md),
a `clippy.toml` in each core crate disallowing hashed collections, clocks and sleeps, and float
arithmetic denied outside tests. Two test modules moved from `HashSet` to `BTreeSet`, two speed
tests allow the clock lints locally, and the signature cache (D-106) uses a `BTreeMap` (hit
path about 0.5 to 0.65 µs at 262,144 entries). `unsafe` stays forbidden by the workspace
lints (D-08, `Cargo.toml`).
"""),
])
patch("README.md", [
("""python3 scripts/check_core_deps.py               # core crates free of I/O dependencies
""","""python3 scripts/check_core_deps.py               # core crates free of I/O dependencies
python3 scripts/check_adr.py                     # decision records, references, crate graph, core determinism (D-179)
"""),
])
patch("docs/verification.md", [
("""Every routine verification run also runs `scripts/check_verification.py`
(decided in the same review).""","""Every routine verification run also runs `scripts/check_verification.py`
(decided in the same review), and since E7.3 `scripts/check_adr.py`: the decision
records, what enforces each, and the crate graph and determinism rules of D-184 and
D-185."""),
])
