#!/usr/bin/env python3
"""Checks the architecture decision records and what they decide (E7.3).

    scripts/check_adr.py              check everything; fail on any error
    scripts/check_adr.py --report     also rewrite docs/adr/enforcement.md (scripts/adr/regen.py does every generated file)
    scripts/check_adr.py --self-test  confirm each check catches its fault
    scripts/check_adr.py --warnings   also list each warning (by default, a count)

Checked (D-179, D-183 to D-185):

- every record's front matter (the subset `scripts/adr/adr.py` reads), file
  name, status, kind, area, date and roles, and its MADR sections;
- unique IDs; links to records that exist; `supersedes` and `superseded_by`
  agreeing both ways, and `superseded` exactly when a successor is named;
- every `enforced_by` entry: a test (resolved as `check_verification.py`
  resolves citations), a script, a TLC configuration, an allowed
  configuration file (D-183), or `review` alone;
- the target: every accepted record of kind `code` names something other
  than `review`;
- every `D-xx` reference in code, tests, scripts and docs names a record
  that is not rejected (a superseded or deprecated one is a warning);
- the generated index in docs/decisions.md and docs/adr/enforcement.md;
- the workspace crate graph against the allowed edges (D-184);
- each core crate's determinism configuration (D-185);
- every test docs/verification.md cites (scripts/check_verification.py), so
  CI checks the verification document too;
- the toolchain in rust-toolchain.toml equal to RUST_TOOLCHAIN in ci.yml, and in any
  other workflow that sets it (D-189);
- the team files (D-187): `.github/CODEOWNERS` and the generated part of
  docs/overview.md up to date, every `SENSITIVE` path of the review gate
  present, the pull request template's sections, and the required checks of
  `.github/rulesets/` naming exactly the jobs that run on every pull request.

Standard library only; manifests are read line by line, so any Python 3.8+.
"""

import json
import os
import re
import shutil
import sys
import tempfile
from datetime import date
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
sys.path.insert(0, str(HERE / "adr"))
import adr  # noqa: E402
import check_verification  # noqa: E402
import index  # noqa: E402
import team  # noqa: E402

ROOT = HERE.parent
REPORT = Path("docs/adr/enforcement.md")
SECTIONS = ("## Context and problem", "## Options considered", "## Decision",
            "## Consequences", "## Confirmation")
ROLE = re.compile(r"^[a-z][a-z0-9-]*$")
REF = re.compile(r"(?<![\w-])D-(\d{2,3})(?!\d)")
CONFIG_FILES = re.compile(
    r"^(Cargo\.toml|deny\.toml|rust-toolchain\.toml|crates/[a-z0-9_-]+/clippy\.toml"
    r"|\.github/workflows/[\w.-]+\.ya?ml)$")
SCRIPT = re.compile(r"^(scripts|tools)/[\w./-]+\.(py|sh)$")
TLC = re.compile(r"^spec/tla/[\w-]+\.cfg$")
# D-191: a web test file counts in `enforced_by` by its path, and so does a
# web check script that CI runs (D-181's bundle check) and an end-to-end
# spec (D-196).
WEB_TEST = re.compile(r"^web/(app|sdk|e2e)/([\w./-]+\.(test|spec)\.tsx?|scripts/[\w.-]+\.ts)$")
SKIPPED_DIRS = {"target", "node_modules", ".next"}
SCANNED = ("crates/**/*.rs", "scripts/**/*.py", "tools/**/*.py", "docs/**/*.md", "spec/**/*.tla",
           "spec/**/*.cfg", "spec/**/*.sh", "README.md", "CONTRIBUTING.md", ".github/**/*.yml", "*.toml", "crates/*/*.toml",
           "web/**/*.ts", "web/**/*.tsx", "web/**/*.md")
HISTORY = ("docs/adr/", "docs/decisions.md", "scripts/adr/", "scripts/check_adr.py")

CORE = ("types", "crypto", "safety", "pacemaker", "consensus", "execution", "mempool", "orderbook")
DISALLOWED = ("std::collections::HashMap", "std::collections::HashSet",
              "std::collections::hash_map::RandomState", "std::hash::RandomState",
              "std::time::Instant", "std::time::SystemTime", "std::time::Instant::now",
              "std::time::SystemTime::now", "std::thread::sleep")
FLOATS = "#![cfg_attr(not(test), deny(clippy::float_arithmetic))]"

# D-187: workflows whose jobs are not required checks, and why. Every other job
# of a workflow is a required check in one ruleset of .github/rulesets/.
NOT_REQUIRED = {
    "tla.yml": "runs only when spec/tla changes; a path-filtered check cannot be required",
    "adr-review.yml": "advisory (D-186)",
}
ACTIONS_APP = 15368  # GitHub Actions: a required check must come from a workflow
TEMPLATE = Path(".github/pull_request_template.md")
TEMPLATE_SECTIONS = ("## What and why", "## Verification", "## Evidence", "## Decisions")

# D-184: allowed normal and build dependencies between workspace crates, each
# with the decisions that allow it. Dev-dependencies are not checked.
ALLOWED = {
    "crypto": {"types": ["D-27"]},
    "safety": {"types": ["D-27", "D-36"]},
    "pacemaker": {"types": ["D-32"]},
    "execution": {"types": ["D-27", "D-52"]},
    "mempool": {"types": ["D-89"]},
    "storage": {"types": ["D-27", "D-78"]},
    "consensus": {"types": ["D-27"], "safety": ["D-44"], "pacemaker": ["D-32"]},
    "orderbook": {"types": ["D-119"], "execution": ["D-119", "D-123"]},
    "network": {"types": ["D-75"], "crypto": ["D-75"]},
    "config": {"types": ["D-28"], "crypto": ["D-24"], "execution": ["D-123"], "orderbook": ["D-123"]},
    "testkit": {"types": ["D-184"], "crypto": ["D-184"], "config": ["D-184"]},
    "sim": {dep: ["D-48"] for dep in ("types", "crypto", "safety", "pacemaker", "consensus",
                                      "execution", "orderbook", "config", "testkit")},
    "node": {dep: ["D-82"] for dep in ("types", "crypto", "safety", "pacemaker", "consensus",
                                       "execution", "orderbook", "mempool", "network", "storage",
                                       "config")},
}


class Findings:
    def __init__(self):
        self.errors, self.warnings = [], []

    def error(self, where, message):
        self.errors.append(f"{where}: {message}")

    def warn(self, where, message):
        self.warnings.append(f"{where}: {message}")


def load_records(root, out):
    records = []
    for path in adr.adr_files(root / "docs/adr"):
        rel = path.relative_to(root)
        try:
            records.append(adr.load(path))
        except adr.FrontMatterError as e:
            out.error(rel, str(e))
    return records


def check_record(root, r, ids, tests, out):
    rel = r.path.relative_to(root)
    m = r.meta
    if not adr.ID.match(m["id"]):
        out.error(rel, f"`id` {m['id']} is not D- and digits")
    if not r.path.name.startswith(m["id"] + "-"):
        out.error(rel, f"the file name does not start with its id {m['id']}-")
    if m["status"] not in adr.STATUSES:
        out.error(rel, f"status `{m['status']}` is not one of {', '.join(adr.STATUSES)}")
    if m["kind"] not in adr.KINDS:
        out.error(rel, f"kind `{m['kind']}` is not one of {', '.join(adr.KINDS)}")
    if m["area"] not in adr.AREAS:
        out.error(rel, f"area `{m['area']}` is not one of the D-179 areas")
    try:
        if not adr.DATE.match(m["date"]):
            raise ValueError
        date.fromisoformat(m["date"])
    except ValueError:
        out.error(rel, f"date `{m['date']}` is not YYYY-MM-DD")
    if not m["deciders"] or not all(ROLE.match(d) for d in m["deciders"]):
        out.error(rel, "deciders are roles: lowercase words such as `maintainer`")
    for key in ("refines", "supersedes", "superseded_by"):
        for target in m[key]:
            if target == m["id"]:
                out.error(rel, f"`{key}` names the record itself")
            elif target not in ids:
                out.error(rel, f"`{key}` names {target}, which has no record")
    if (m["status"] == "superseded") != bool(m["superseded_by"]):
        out.error(rel, "status `superseded` exactly when `superseded_by` names a successor")
    if f"\n# {m['id']}: " not in "\n" + r.body.lstrip("\n"):
        out.error(rel, f"the body starts with `# {m['id']}: <title>`")
    at = -1
    for section in SECTIONS:
        found = r.body.find("\n" + section + "\n")
        if found < 0 or found < at:
            out.error(rel, f"missing or out of order: `{section}`")
            break
        at = found
    check_enforcement(root, r, tests, out)


def check_enforcement(root, r, tests, out):
    rel = r.path.relative_to(root)
    entries = r.meta["enforced_by"]
    if not entries:
        out.error(rel, "`enforced_by` is empty: name a check, or `review`")
    if "review" in entries and len(entries) > 1:
        out.error(rel, "`review` stands alone in `enforced_by`")
    for entry in entries:
        if entry == "review":
            continue
        if "::" in entry:
            name = entry.rsplit("::", 1)[1]
            if not check_verification.found(entry, name, tests, set()):
                out.error(rel, f"`enforced_by` test {entry} does not exist where its path leads")
        elif not (SCRIPT.match(entry) or TLC.match(entry) or CONFIG_FILES.match(entry)
                  or WEB_TEST.match(entry)):
            out.error(rel, f"`enforced_by` {entry} is not a test, script, TLC configuration, "
                           "web test file or script (D-191) or allowed configuration file (D-183)")
        elif not (root / entry).is_file():
            out.error(rel, f"`enforced_by` {entry} does not exist")
    if (r.meta["status"] == "accepted" and r.meta["kind"] == "code" and entries == ["review"]):
        out.error(rel, "an accepted `code` decision names a test, script, model or configuration "
                       "file, not `review` alone (D-179)")


def check_links(root, records, out):
    by_id = {}
    for r in records:
        if r.id in by_id:
            out.error(r.path.relative_to(root), f"{r.id} is also {by_id[r.id].path.name}")
        by_id[r.id] = r
    for r in records:
        for newer in r.meta["superseded_by"]:
            other = by_id.get(newer)
            if other and r.id not in other.meta["supersedes"]:
                out.error(r.path.relative_to(root), f"superseded by {newer}, whose `supersedes` "
                                                     f"does not name {r.id}")
        for older in r.meta["supersedes"]:
            other = by_id.get(older)
            if other and r.id not in other.meta["superseded_by"]:
                out.error(r.path.relative_to(root), f"supersedes {older}, whose `superseded_by` "
                                                     f"does not name {r.id}")
    return by_id


def scanned(root, pattern):
    """The files `pattern` names, never inside build output or installed
    packages (pruned while walking, so `web/node_modules` is not read)."""
    if not pattern.startswith("web/"):
        yield from sorted(root.glob(pattern))
        return
    suffix = pattern.rsplit("*", 1)[1]
    for here, dirs, files in os.walk(root / "web"):
        dirs[:] = sorted(d for d in dirs if d not in SKIPPED_DIRS)
        for name in sorted(files):
            if name.endswith(suffix):
                yield Path(here) / name


def check_references(root, by_id, out):
    seen = set()
    for pattern in SCANNED:
        for path in scanned(root, pattern):
            rel = path.relative_to(root).as_posix()
            if rel in seen or "/target/" in f"/{rel}" or not path.is_file():
                continue
            seen.add(rel)
            history = rel.startswith(HISTORY)
            for number, line in enumerate(path.read_text(errors="replace").split("\n"), 1):
                for m in REF.finditer(line):
                    ident = f"D-{int(m.group(1)):02d}"
                    record = by_id.get(ident)
                    if record is None:
                        out.error(f"{rel}:{number}", f"{m.group(0)} names no decision record")
                    elif record.meta["status"] == "rejected":
                        out.error(f"{rel}:{number}", f"{ident} was rejected")
                    elif record.meta["status"] in ("superseded", "deprecated") and not history:
                        successor = ", ".join(record.meta["superseded_by"]) or "none"
                        out.warn(f"{rel}:{number}", f"{ident} is {record.meta['status']} "
                                                    f"(successor: {successor})")


SECTION = re.compile(r"^\[(.+)\]\s*$")
DEP_KEY = re.compile(r"^sagittarius-([a-z0-9_-]+)\s*(?:\.|=)")
NAME = re.compile(r'^name\s*=\s*"sagittarius-([a-z0-9_-]+)"')
NORMAL = re.compile(r"^(?:target\..+\.)?(?:dependencies|build-dependencies)$")


def workspace_edges(root):
    """Each workspace crate's normal and build dependencies on other workspace
    crates, read from its manifest's section headers and keys (D-184)."""
    edges = {}
    for manifest in sorted((root / "crates").glob("*/Cargo.toml")):
        name, deps, section = None, set(), ""
        for line in manifest.read_text().split("\n"):
            line = line.strip()
            header = SECTION.match(line)
            if header:
                section = header.group(1).strip()
                continue
            if section == "package" and NAME.match(line):
                name = NAME.match(line).group(1)
            elif NORMAL.match(section) and DEP_KEY.match(line):
                deps.add(DEP_KEY.match(line).group(1))
        deps.discard(name)
        edges[name] = deps
    return edges


def check_graph(root, by_id, out, allowed=None):
    allowed = ALLOWED if allowed is None else allowed
    edges = workspace_edges(root)
    for crate, deps in sorted(edges.items()):
        for dep in sorted(deps - set(allowed.get(crate, {}))):
            out.error(f"crates/{crate}/Cargo.toml", f"{crate} may not depend on {dep}: no "
                                                     "allowed edge (D-184); add one citing its decision")
    for crate, deps in sorted(allowed.items()):
        for dep, reasons in sorted(deps.items()):
            if dep not in edges.get(crate, set()):
                out.error("scripts/check_adr.py", f"allowed edge {crate} -> {dep} is no longer "
                                                  "used; remove it (D-184)")
            for reason in reasons:
                record = by_id.get(reason)
                if record is None or record.meta["status"] in ("rejected", "superseded", "deprecated"):
                    out.error("scripts/check_adr.py", f"edge {crate} -> {dep} cites {reason}, "
                                                      "which is not an accepted or proposed record")


def check_core(root, out):
    for crate in CORE:
        config = root / "crates" / crate / "clippy.toml"
        if not config.is_file():
            out.error(f"crates/{crate}", "core crate without clippy.toml (D-185)")
        else:
            listed = set(re.findall(r'path\s*=\s*"([^"]+)"', config.read_text()))
            for path in DISALLOWED:
                if path not in listed:
                    out.error(f"crates/{crate}/clippy.toml", f"does not disallow {path} (D-185)")
        lib = root / "crates" / crate / "src" / "lib.rs"
        if not lib.is_file() or FLOATS not in lib.read_text():
            out.error(f"crates/{crate}/src/lib.rs", f"missing `{FLOATS}` (D-185)")


JOB = re.compile(r"^  ([A-Za-z0-9_-]+):\s*$")
JOB_NAME = re.compile(r"^    name:\s*(.+?)\s*$")


def job_names(path):
    """The check names of a workflow's jobs: each job's `name`, else its key."""
    names, current, in_jobs = [], None, False
    for line in path.read_text().splitlines():
        if re.match(r"^\S", line):
            in_jobs = line.rstrip() == "jobs:"
            continue
        if not in_jobs:
            continue
        job = JOB.match(line)
        if job:
            current = job[1]
            names.append(current)
            continue
        named = JOB_NAME.match(line)
        if named and current and names and names[-1] == current:
            value = named[1]
            if value[:1] in "\"'" and value[-1:] == value[:1]:
                value = value[1:-1]
            names[-1] = value
            current = None
    return names


CHANNEL = re.compile(r'^channel\s*=\s*"([^"]+)"\s*$', re.M)
CI_TOOLCHAIN = re.compile(r"^\s+RUST_TOOLCHAIN:\s*(\S+)\s*$", re.M)


def check_toolchain(root, out):
    """D-189: local builds use the toolchain CI uses."""
    pinned = root / "rust-toolchain.toml"
    ci = root / ".github/workflows/ci.yml"
    channel = CHANNEL.search(pinned.read_text()) if pinned.is_file() else None
    used = CI_TOOLCHAIN.search(ci.read_text()) if ci.is_file() else None
    if not channel:
        out.error("rust-toolchain.toml", "missing, or without `channel = \"...\"` (D-189)")
    elif not used:
        out.error(".github/workflows/ci.yml", "no `RUST_TOOLCHAIN:` in `env` (D-08, D-189)")
    elif channel[1] != used[1]:
        out.error("rust-toolchain.toml", f"channel {channel[1]} differs from CI's RUST_TOOLCHAIN {used[1]} (D-189)")
    # Other workflows that build Rust (web.yml's end-to-end job) pin the same.
    for wf in sorted((root / ".github/workflows").glob("*.y*ml")):
        if wf.name == "ci.yml":
            continue
        for other in CI_TOOLCHAIN.findall(wf.read_text()):
            if channel and other != channel[1]:
                out.error(f".github/workflows/{wf.name}",
                          f"RUST_TOOLCHAIN {other} differs from rust-toolchain.toml's {channel[1]} (D-189)")


def check_team(root, records, out, allowed):
    for path, message in team.stale(root, records, allowed):
        out.error(path, message)
    for prefix, kind in adr.SENSITIVE:
        if not (root / prefix).exists():
            out.error("scripts/adr/adr.py", f"SENSITIVE path `{prefix}` ({kind}) does not exist: "
                      "the review gate would not see changes there")
    template = root / TEMPLATE
    text = template.read_text() if template.is_file() else ""
    for heading in TEMPLATE_SECTIONS:
        if not re.search(rf"^{re.escape(heading)}\s*$", text, re.M):
            out.error(TEMPLATE.as_posix(), f"no `{heading}` section (scripts/review_gate.py reads it)")
    jobs = {}
    for wf in sorted((root / ".github/workflows").glob("*.y*ml")):
        if wf.name not in NOT_REQUIRED:
            for name in job_names(wf):
                jobs[name] = wf.name
    required = {}
    for rs in sorted((root / ".github/rulesets").glob("main-*.json")):
        try:
            data = json.loads(rs.read_text())
        except ValueError as e:
            out.error(rs.relative_to(root), f"not JSON: {e}")
            continue
        for rule in data.get("rules", []):
            if rule.get("type") != "required_status_checks":
                continue
            for c in rule.get("parameters", {}).get("required_status_checks", []):
                if c.get("context") in required:
                    out.error(rs.relative_to(root), f"`{c.get('context')}` is required twice")
                required[c.get("context")] = rs.name
                if c.get("integration_id") != ACTIONS_APP:
                    out.error(rs.relative_to(root), f"`{c.get('context')}` must come from GitHub Actions "
                              f"(integration_id {ACTIONS_APP})")
    for name, rs in sorted(required.items()):
        if name not in jobs:
            out.error(f".github/rulesets/{rs}", f"required check `{name}` names no job of a pull request workflow")
    for name, wf in sorted(jobs.items()):
        if name not in required:
            out.error(f".github/workflows/{wf}", f"job `{name}` is not a required check in .github/rulesets/ "
                      "(or list the workflow in NOT_REQUIRED with its reason)")


def report(records):
    accepted = [r for r in records if r.meta["status"] == "accepted"]
    lines = [
        "# ADR enforcement",
        "",
        "Generated by `scripts/check_adr.py --report` from the records in this directory; "
        "`scripts/check_adr.py` fails when it is out of date. The target (D-179): every "
        "accepted record of kind `code` names a test, script, TLC model or configuration "
        "file in `enforced_by`, never `review` alone. Records of kind `intent` and "
        "`infrastructure` may rely on review.",
        "",
        "| Area | Accepted | Code | Code enforced | Intent and infrastructure | Of those, enforced |",
        "| --- | --- | --- | --- | --- | --- |",
    ]
    totals = [0, 0, 0, 0, 0]
    for area in adr.AREAS:
        group = [r for r in accepted if r.meta["area"] == area]
        if not group:
            continue
        code = [r for r in group if r.meta["kind"] == "code"]
        other = [r for r in group if r.meta["kind"] != "code"]
        row = [len(group), len(code), sum(r.meta["enforced_by"] != ["review"] for r in code),
               len(other), sum(r.meta["enforced_by"] != ["review"] for r in other)]
        totals = [a + b for a, b in zip(totals, row)]
        lines.append(f"| {area} | " + " | ".join(str(x) for x in row) + " |")
    lines.append("| **all** | " + " | ".join(f"**{x}**" for x in totals) + " |")
    review = [r for r in accepted if r.meta["enforced_by"] == ["review"]]
    lines += ["", "## Accepted records enforced by review alone", ""]
    if review:
        lines += [f"- [{r.id}]({r.path.name}) ({r.meta['kind']}, {r.meta['area']}): "
                  f"{r.meta['title']}" for r in review]
    else:
        lines.append("None.")
    kinds = {}
    for r in accepted:
        for entry in r.meta["enforced_by"]:
            kind = ("review" if entry == "review" else "test" if "::" in entry else
                    "TLC model" if TLC.match(entry) else "script" if SCRIPT.match(entry)
                    else "configuration file")
            kinds[kind] = kinds.get(kind, 0) + 1
    lines += ["", "## Enforcement entries of accepted records, by kind", "",
              "| Kind | Entries |", "| --- | --- |"]
    lines += [f"| {k} | {kinds[k]} |" for k in sorted(kinds)]
    others = [r for r in records if r.meta["status"] != "accepted"]
    lines += ["", f"Not counted: {len(others)} records that are not accepted "
              f"({', '.join(sorted({r.meta['status'] for r in others}))})." if others else ""]
    return "\n".join(lines).rstrip("\n") + "\n"


def run(root, write_report=False, allowed=None):
    out = Findings()
    records = load_records(root, out)
    ids = {r.id for r in records}
    tests = check_verification.tests_in(root)
    for r in records:
        check_record(root, r, ids, tests, out)
    by_id = check_links(root, records, out)
    check_references(root, by_id, out)
    log = root / "docs/decisions.md"
    text = log.read_text()
    if index.START not in text or index.END not in text:
        out.error("docs/decisions.md", "no index markers")
    else:
        head, rest = text.split(index.START, 1)
        _, tail = rest.split(index.END, 1)
        if head + index.render(records) + tail != text:
            out.error("docs/decisions.md", "the index is out of date: run scripts/adr/regen.py")
    fresh = report(records)
    if write_report:
        (root / REPORT).write_text(fresh)
    elif not (root / REPORT).is_file() or (root / REPORT).read_text() != fresh:
        out.error(REPORT.as_posix(), "out of date: run scripts/adr/regen.py")
    check_graph(root, by_id, out, allowed)
    check_core(root, out)
    vectors = check_verification.vectors_in(root)
    for number, span in check_verification.check((root / "docs/verification.md").read_text(), tests, vectors):
        out.error(f"docs/verification.md:{number}", f"no test named `{span}`")
    check_toolchain(root, out)
    check_team(root, records, out, allowed if allowed is not None else ALLOWED)
    return out, records


GHOST = "D-" + "999"  # a number no record has, spelled so this file does not cite it


def self_test():
    """Each fault, made in a copy of the repository, is caught."""
    def copy():
        tmp = Path(tempfile.mkdtemp(prefix="check-adr-"))
        for part in ("docs", "scripts", "tools", "spec", ".github"):
            if (ROOT / part).exists():
                shutil.copytree(ROOT / part, tmp / part)
        for f in ("README.md", "Cargo.toml", "deny.toml", "CONTRIBUTING.md", "rust-toolchain.toml"):
            if (ROOT / f).exists():
                shutil.copy(ROOT / f, tmp / f)
        shutil.copytree(ROOT / "crates", tmp / "crates",
                        ignore=shutil.ignore_patterns("target"))
        if (ROOT / "web").exists():
            shutil.copytree(ROOT / "web", tmp / "web",
                            ignore=shutil.ignore_patterns(*SKIPPED_DIRS))
        return tmp

    def first(pattern):
        return next(p for p in (ROOT / "docs/adr").glob(pattern))

    d01, d02, d135 = first("D-01-*.md").name, first("D-02-*.md").name, first("D-135-*.md").name
    faults = [
        ("key order", lambda t: edit(t / "docs/adr" / d01, "status: accepted\ndate:", "date: 2026-10-30\nstatus: accepted\ndate:"),
         "expected key `status`"),
        ("one-way supersession", lambda t: edit(t / "docs/adr" / d135, "supersedes: [D-02]", "supersedes: []"),
         "whose `supersedes` does not name D-02"),
        ("unknown status", lambda t: edit(t / "docs/adr" / d02, "status: superseded", "status: retired"),
         "status `retired`"),
        ("review alone on code", lambda t: replace_enforced(t / "docs/adr" / d01, ["review"]),
         "not `review` alone"),
        ("missing test", lambda t: replace_enforced(t / "docs/adr" / d01, ["consensus/tests/reducer::no_such_test"]),
         "does not exist where its path leads"),
        ("unknown kind of entry", lambda t: replace_enforced(t / "docs/adr" / d01, ["notes.txt"]),
         "allowed configuration file"),
        ("dangling reference", lambda t: append(t / "crates/types/src/lib.rs", f"\n// {GHOST}: nothing\n"),
         f"{GHOST} names no decision record"),
        ("stale index", lambda t: edit(t / "docs/decisions.md", "## Index by status", "## Index by state"),
         "the index is out of date"),
        ("stale report", lambda t: append(t / REPORT, "\nextra\n"), "docs/adr/enforcement.md: out of date"),
        ("forbidden edge", lambda t: edit(t / "crates/consensus/Cargo.toml", "[dependencies]\n",
                                          "[dependencies]\nsagittarius-orderbook.workspace = true\n"),
         "consensus may not depend on orderbook"),
        ("missing clippy.toml", lambda t: (t / "crates/mempool/clippy.toml").unlink(),
         "core crate without clippy.toml"),
        ("missing float lint", lambda t: edit(t / "crates/safety/src/lib.rs", FLOATS, ""),
         "missing `#![cfg_attr(not(test), deny(clippy::float_arithmetic))]`"),
        ("stale CODEOWNERS", lambda t: append(t / ".github/CODEOWNERS", "/crates/ @someone\n"),
         ".github/CODEOWNERS: out of date"),
        ("stale overview", lambda t: edit(t / "docs/overview.md", "| consensus |", "| consensus (old) |"),
         "the generated part is out of date"),
        ("renamed job", lambda t: edit(t / ".github/workflows/ci.yml", "name: dependency policy",
                                       "name: dependencies"),
         "required check `dependency policy` names no job"),
        ("job not required", lambda t: edit(t / ".github/rulesets/main-checks.json",
                                            '{"context": "dependency policy", "integration_id": 15368},', ""),
         "job `dependency policy` is not a required check"),
        ("check from any app", lambda t: edit(t / ".github/rulesets/main-reviews.json",
                                              '"integration_id": 15368', '"integration_id": 1'),
         "must come from GitHub Actions"),
        ("sensitive path moved", lambda t: (t / "crates/orderbook/src/element.rs").unlink(),
         "SENSITIVE path `crates/orderbook/src/element.rs`"),
        ("verification cites a missing test", lambda t: append(t / "docs/verification.md",
                                                               "\n`node/tests/cli::no_such_test_anywhere`\n"),
         "no test named `node/tests/cli::no_such_test_anywhere`"),
        ("missing web test", lambda t: replace_enforced(t / "docs/adr" / first("D-192-*.md").name,
                                                        ["web/sdk/test/nothing.test.ts"]),
         "`enforced_by` web/sdk/test/nothing.test.ts does not exist"),
        ("missing web script", lambda t: replace_enforced(t / "docs/adr" / first("D-181-*.md").name,
                                                          ["web/app/scripts/nothing.ts"]),
         "`enforced_by` web/app/scripts/nothing.ts does not exist"),
        ("web file that is not a test", lambda t: replace_enforced(t / "docs/adr" / first("D-192-*.md").name,
                                                                   ["web/sdk/src/index.ts"]),
         "is not a test, script"),
        ("dangling reference in the web app", lambda t: append(t / "web/sdk/src/index.ts",
                                                               f"\n// {GHOST}: nothing\n"),
         f"web/sdk/src/index.ts:"),
        ("toolchain drift", lambda t: edit(t / "rust-toolchain.toml", 'channel = "', 'channel = "9'),
         "differs from CI's RUST_TOOLCHAIN"),
        ("toolchain drift in another workflow", lambda t: edit(t / ".github/workflows/web.yml",
                                                                "RUST_TOOLCHAIN: 1", "RUST_TOOLCHAIN: 9"),
         "web.yml: RUST_TOOLCHAIN 9"),
        ("template without evidence", lambda t: edit(t / TEMPLATE, "## Evidence", "## Proof"),
         "no `## Evidence` section"),
    ]
    baseline, _ = run(ROOT)
    if baseline.errors:
        print("self-test needs a clean repository first:")
        print("\n".join(baseline.errors))
        return 1
    failed = 0
    for name, make, expected in faults:
        tmp = copy()
        try:
            make(tmp)
            found, _ = run(tmp)
            if not any(expected in e for e in found.errors):
                failed += 1
                print(f"NOT CAUGHT: {name} (wanted `{expected}`; got {found.errors[:3]})")
            else:
                print(f"caught: {name}")
        finally:
            shutil.rmtree(tmp, ignore_errors=True)
    if failed:
        return 1
    print(f"self-test ok: {len(faults)} faults caught")
    return 0


def edit(path, old, new):
    text = path.read_text()
    if old not in text:
        raise SystemExit(f"self-test: `{old}` not in {path}")
    path.write_text(text.replace(old, new, 1))


def append(path, extra):
    path.write_text(path.read_text() + extra)


def replace_enforced(path, entries):
    meta, body, _ = adr.parse(path.read_text())
    meta["enforced_by"] = entries
    path.write_text(adr.render(meta) + body)


def main(argv):
    if argv == ["--self-test"]:
        return self_test()
    if argv not in ([], ["--report"], ["--warnings"]):
        print(__doc__)
        return 2
    out, records = run(ROOT, write_report=argv == ["--report"])
    if argv == ["--warnings"]:
        for w in out.warnings:
            print(f"warning: {w}")
    elif out.warnings:
        print(f"{len(out.warnings)} warnings: references to superseded decisions, kept as history; "
              "new text cites the successor (--warnings lists them)")
    for e in out.errors:
        print(f"error: {e}")
    if out.errors:
        print(f"{len(out.errors)} errors in {len(records)} records and the code they decide")
        return 1
    print(f"ok: {len(records)} records, their links, references, enforcement, the index, "
          "the crate graph, the core crates' configuration and the team files")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
