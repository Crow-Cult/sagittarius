#!/usr/bin/env python3
"""The review gate on pull requests (D-187).

    scripts/review_gate.py form --event EVENT.json --files FILES.jsonl
    scripts/review_gate.py approvals --event EVENT.json --files FILES.jsonl --reviews REVIEWS.jsonl
    scripts/review_gate.py local --title TITLE --body-file FILE [--base main]
    scripts/review_gate.py --self-test

`local` runs the form check before you open the pull request: the title and
description you will paste, and the files your branch changes since it left
`--base` (`git diff --name-status -M BASE...HEAD`; commit first).

`form` is required on main for everyone (ruleset "main: checks"):

- the title is `<area>: <summary>`, one of the D-179 areas, at most 72
  characters, without a closing full stop; with squash merging it becomes the
  commit's subject line;
- every decision record the pull request adds or changes has a trailer line
  `Decision: D-xxx` in the description, and every trailer names a record;
- a change to consensus, safety, crypto, encodings or storage formats
  (`SENSITIVE` in scripts/adr/adr.py) lists evidence under `## Evidence`, each
  item in backticks: a TLC configuration (`spec/tla/equal.cfg`), the
  vectors (`tools/vectors/gen.py --check` or a vector's name), or a test cited
  as docs/verification.md cites them (`storage/tests/crash::name`). Every
  item must exist.

`approvals` is required through the ruleset "main: reviews", which a
repository administrator can bypass (recorded by GitHub): a sensitive change
needs two approvals of its head commit from two people other than its author.

EVENT is the GitHub event (`$GITHUB_EVENT_PATH`, `pull_request` or
`pull_request_review`); FILES and REVIEWS are JSON lines, one object per file
(`filename`, `previous_filename`, `status`) or per review (`user`, `type`,
`state`, `commit_id`), as `.github/workflows/review-gate.yml` fetches them.
Standard library only.
"""

import json
import os
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
sys.path.insert(0, str(HERE / "adr"))
import adr  # noqa: E402
import check_verification  # noqa: E402

ROOT = HERE.parent
TITLE_MAX = 72
TITLE = re.compile(r"^(?P<area>[a-z]+): (?P<summary>\S.*)$")
TRAILER = re.compile(r"^Decision: (D-\d{2,3})[ \t]*$", re.M)
RECORD = re.compile(r"^docs/adr/(D-\d{2,3})-[\w-]+\.md$")
COMMENT = re.compile(r"<!--.*?-->", re.S)
SPAN = re.compile(r"`([^`\n]+)`")
TLC = re.compile(r"^spec/tla/[\w-]+\.cfg$")
VECTORS_RUN = "tools/vectors/gen.py --check"
APPROVALS = 2


def body_of(pr):
    return COMMENT.sub("", pr.get("body") or "")


def section(body, heading):
    """The text under `## heading` up to the next `## `, or None."""
    match = re.search(rf"^## {re.escape(heading)}[ \t]*$", body, re.M)
    if not match:
        return None
    rest = body[match.end():]
    end = re.search(r"^## ", rest, re.M)
    return rest[: end.start()] if end else rest


def paths(files):
    for f in files:
        yield f["filename"]
        if f.get("previous_filename"):
            yield f["previous_filename"]


def sensitive(files):
    """{path: kind} for the changed paths that need two approvals."""
    found = {}
    for path in paths(files):
        kind = adr.sensitive_kind(path)
        if kind:
            found[path] = kind
    return found


def evidence_item(span, root, tests, vectors):
    """Whether one backticked evidence item names something that exists."""
    if TLC.match(span):
        return (root / span).is_file()
    if span == VECTORS_RUN:
        return (root / "tools/vectors/gen.py").is_file()
    if span in vectors:
        return True
    if "::" in span or "/" in span:
        name = re.split(r"::|/", span)[-1]
        return check_verification.found(span, name, tests, vectors)
    return False


def form(pr, files, root=ROOT):
    errors = []
    title = pr.get("title") or ""
    m = TITLE.match(title)
    if not m:
        errors.append(f"title `{title}`: write `<area>: <summary>` (CONTRIBUTING.md)")
    elif m["area"] not in adr.AREAS:
        errors.append(f"title: `{m['area']}` is not an area; one of {', '.join(adr.AREAS)}")
    if len(title) > TITLE_MAX:
        errors.append(f"title: {len(title)} characters, at most {TITLE_MAX}")
    if title.rstrip().endswith("."):
        errors.append("title: no closing full stop")

    body = body_of(pr)
    trailers = set(TRAILER.findall(body))
    records = {r.id for r in adr.load_all(root / "docs/adr")} if (root / "docs/adr").is_dir() else set()
    touched = sorted({RECORD.match(p)[1] for p in paths(files) if RECORD.match(p)},
                     key=lambda i: int(i[2:]))
    for rid in touched:
        if rid not in trailers:
            errors.append(f"{rid} is added or changed: add the trailer `Decision: {rid}` to the description")
    for rid in sorted(trailers - records, key=lambda i: int(i[2:])):
        errors.append(f"trailer `Decision: {rid}` names no decision record")

    why = sensitive(files)
    if why:
        kinds = ", ".join(sorted(set(why.values())))
        text = section(body, "Evidence")
        spans = SPAN.findall(text or "")
        if not spans:
            errors.append(f"touches {kinds} ({len(why)} file{'s' if len(why) > 1 else ''}, e.g. {sorted(why)[0]}): "
                          "list evidence under `## Evidence`: a TLC configuration, the vectors, or a test")
        else:
            tests = check_verification.tests_in(root)
            vectors = check_verification.vectors_in(root)
            for span in spans:
                if not evidence_item(span, root, tests, vectors):
                    errors.append(f"evidence `{span}` names no TLC configuration, vector run, "
                                  "vector or test in this pull request's tree")
    return errors


def approvals(pr, files, reviews):
    """Errors for a sensitive change without two approvals of its head commit
    from people other than the author. GitHub's semantics: a person's latest
    review that approves, requests changes or is dismissed is their state; a
    later comment changes nothing."""
    why = sensitive(files)
    if not why:
        return []
    author = pr["user"]["login"]
    head = pr["head"]["sha"]
    state = {}
    for r in reviews:
        if r.get("type") == "Bot" or r["user"] == author:
            continue
        if r["state"] in ("APPROVED", "CHANGES_REQUESTED", "DISMISSED"):
            state[r["user"]] = (r["state"], r.get("commit_id"))
    approved = sorted(u for u, (s, c) in state.items() if s == "APPROVED" and c == head)
    stale = sorted(u for u, (s, c) in state.items() if s == "APPROVED" and c != head)
    if len(approved) >= APPROVALS:
        return []
    kinds = ", ".join(sorted(set(why.values())))
    note = f"; approvals of an earlier commit do not count ({', '.join(stale)})" if stale else ""
    return [f"touches {kinds}: needs {APPROVALS} approvals of {head[:12]} from people other than "
            f"{author}, has {len(approved)}{' (' + ', '.join(approved) + ')' if approved else ''}{note}"]


def name_status(text):
    """Files from `git diff --name-status -M`, in the pull request API's shape."""
    files = []
    for line in text.splitlines():
        parts = line.split("\t")
        if len(parts) == 3 and parts[0].startswith(("R", "C")):
            files.append({"filename": parts[2], "previous_filename": parts[1], "status": "renamed"})
        elif len(parts) == 2:
            files.append({"filename": parts[1], "previous_filename": None, "status": parts[0]})
    return files


def local(args):
    import subprocess
    base = args.get("--base", "main")
    diff = subprocess.run(["git", "diff", "--name-status", "-M", f"{base}...HEAD"],
                          cwd=ROOT, capture_output=True, text=True)
    if diff.returncode != 0:
        print(diff.stderr.strip())
        return 2
    files = name_status(diff.stdout)
    pr = {"title": args["--title"], "body": Path(args["--body-file"]).read_text()}
    print(f"{len(files)} files changed since {base}")
    return report("form (local)", form(pr, files))


def read_lines(path):
    text = Path(path).read_text()
    return [json.loads(line) for line in text.splitlines() if line.strip()]


def report(name, errors):
    lines = [f"### Review gate: {name}", ""]
    lines += [f"- {e}" for e in errors] if errors else ["Passed."]
    text = "\n".join(lines) + "\n"
    print(text)
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a") as f:
            f.write(text)
    return 1 if errors else 0


def self_test():
    """Each rule, broken in a synthetic pull request, is caught; the clean ones pass."""
    vectors = sorted(check_verification.vectors_in(ROOT))
    tla = sorted((ROOT / "spec/tla").glob("*.cfg"))
    record = adr.adr_files(ROOT / "docs/adr")[0]
    rid = record.name.split("-")[0] + "-" + record.name.split("-")[1]
    pr = {"title": "consensus: refuse votes for a halted chain", "user": {"login": "ana"},
          "head": {"sha": "a" * 40},
          "body": f"## Evidence\n\n- `{tla[0].relative_to(ROOT).as_posix()}`\n\n"
                  f"## Decisions\n\nDecision: {rid}\n"}
    consensus = [{"filename": "crates/consensus/src/reducer.rs", "status": "modified"}]
    plain = [{"filename": "scripts/devnet.py", "status": "modified"}]
    with_record = consensus + [{"filename": record.relative_to(ROOT).as_posix(), "status": "modified"}]

    def review(user, state, sha="a" * 40, kind="User"):
        return {"user": user, "type": kind, "state": state, "commit_id": sha}

    def edited(**changes):
        return {**pr, **changes}

    form_cases = [
        ("clean, sensitive", pr, with_record, None),
        ("clean, not sensitive", edited(body=""), plain, None),
        ("no area", edited(title="refuse votes for a halted chain"), plain, "write `<area>: <summary>`"),
        ("unknown area", edited(title="engine: refuse votes"), plain, "is not an area"),
        ("title of 73 characters", edited(title="consensus: " + "x" * 62), plain, "at most 72"),
        ("title of 72 characters", edited(title="consensus: " + "x" * 61), plain, None),
        ("full stop", edited(title="consensus: refuse votes."), plain, "no closing full stop"),
        ("record without trailer", edited(body=pr["body"].replace(f"Decision: {rid}", "")), with_record,
         f"add the trailer `Decision: {rid}`"),
        ("trailer in a comment", edited(body=pr["body"].replace(f"Decision: {rid}", f"<!--\nDecision: {rid}\n-->")),
         with_record, f"add the trailer `Decision: {rid}`"),
        ("trailer to nothing", edited(body=pr["body"] + "Decision: D-" + "999\n"), with_record, "names no decision record"),
        ("no evidence", edited(body=f"Decision: {rid}\n"), with_record, "list evidence under `## Evidence`"),
        ("evidence in another section", edited(body=f"## Notes\n\n`{tla[0].name}`\n"), consensus,
         "list evidence under `## Evidence`"),
        ("missing TLC file", edited(body="## Evidence\n\n`spec/tla/Nothing.cfg`\n"), consensus, "names no TLC"),
        ("missing test", edited(body="## Evidence\n\n`storage/tests/crash::no_such_test`\n"), consensus, "names no TLC"),
        ("renamed out of a sensitive path", edited(body=""),
         [{"filename": "crates/consensus/tests/moved.rs", "previous_filename": "crates/safety/src/rules.rs",
           "status": "renamed"}], "list evidence"),
    ]
    good_evidence = ["`tools/vectors/gen.py --check`", f"`{vectors[0]}`"]
    failed = 0
    for name, case, files, expected in form_cases:
        errors = form(case, files)
        ok = not errors if expected is None else any(expected in e for e in errors)
        if not ok:
            failed += 1
            print(f"NOT AS EXPECTED: form, {name} (wanted {expected or 'no errors'}; got {errors})")
    for item in good_evidence:
        errors = form(edited(body=f"## Evidence\n\n{item}\n"), consensus)
        if errors:
            failed += 1
            print(f"NOT AS EXPECTED: evidence {item} refused: {errors}")
    tests = check_verification.tests_in(ROOT)
    some = next(iter(sorted(tests)))
    segs = sorted(next(iter(tests[some])))
    cited = "/".join(segs) + "::" + some
    if form(edited(body=f"## Evidence\n\n`{cited}`\n"), consensus):
        failed += 1
        print(f"NOT AS EXPECTED: evidence test `{cited}` refused")

    sha_old = "b" * 40
    approval_cases = [
        ("two approvals", consensus, [review("bo", "APPROVED"), review("cy", "APPROVED")], None),
        ("not sensitive needs none", plain, [], None),
        ("one approval", consensus, [review("bo", "APPROVED")], "has 1"),
        ("author approves", consensus, [review("ana", "APPROVED"), review("bo", "APPROVED")], "has 1"),
        ("bot approves", consensus, [review("ci", "APPROVED", kind="Bot"), review("bo", "APPROVED")], "has 1"),
        ("one person twice", consensus, [review("bo", "APPROVED"), review("bo", "APPROVED")], "has 1"),
        ("stale approval", consensus, [review("bo", "APPROVED", sha_old), review("cy", "APPROVED")],
         "earlier commit do not count (bo)"),
        ("approval withdrawn", consensus,
         [review("bo", "APPROVED"), review("cy", "APPROVED"), review("cy", "CHANGES_REQUESTED")], "has 1"),
        ("approval dismissed", consensus,
         [review("bo", "APPROVED"), review("cy", "APPROVED"), review("cy", "DISMISSED")], "has 1"),
        ("comment keeps approval", consensus,
         [review("bo", "APPROVED"), review("cy", "APPROVED"), review("cy", "COMMENTED")], None),
        ("approval after changes requested", consensus,
         [review("bo", "CHANGES_REQUESTED"), review("bo", "APPROVED"), review("cy", "APPROVED")], None),
    ]
    for name, files, reviews, expected in approval_cases:
        errors = approvals(pr, files, reviews)
        ok = not errors if expected is None else any(expected in e for e in errors)
        if not ok:
            failed += 1
            print(f"NOT AS EXPECTED: approvals, {name} (wanted {expected or 'no errors'}; got {errors})")
    parsed = name_status("M\tcrates/types/src/codec.rs\nR087\tcrates/safety/src/a.rs\tcrates/safety/src/b.rs\n"
                         "A\tdocs/adr/D-187-team-workflow.md\n")
    if [f["filename"] for f in parsed] != ["crates/types/src/codec.rs", "crates/safety/src/b.rs",
                                           "docs/adr/D-187-team-workflow.md"] \
            or parsed[1]["previous_filename"] != "crates/safety/src/a.rs":
        failed += 1
        print(f"NOT AS EXPECTED: git name-status parsing: {parsed}")
    total = len(form_cases) + 4 + len(approval_cases)
    if failed:
        print(f"self-test failed: {failed} of {total} cases")
        return 1
    print(f"self-test ok: {total} cases")
    return 0


def main(argv):
    if argv == ["--self-test"]:
        return self_test()
    if argv[:1] == ["local"]:
        args = dict(zip(argv[1::2], argv[2::2]))
        if len(argv[1:]) != 2 * len(args) or not {"--title", "--body-file"} <= set(args) \
                or not set(args) <= {"--title", "--body-file", "--base"}:
            print(__doc__)
            return 2
        return local(args)
    if not argv or argv[0] not in ("form", "approvals"):
        print(__doc__)
        return 2
    args = dict(zip(argv[1::2], argv[2::2]))
    needed = {"--event", "--files"} | ({"--reviews"} if argv[0] == "approvals" else set())
    if len(argv[1:]) != 2 * len(args) or set(args) != needed:
        print(__doc__)
        return 2
    pr = json.loads(Path(args["--event"]).read_text())["pull_request"]
    files = read_lines(args["--files"])
    if argv[0] == "form":
        return report("form", form(pr, files))
    return report("approvals", approvals(pr, files, read_lines(args["--reviews"])))


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
