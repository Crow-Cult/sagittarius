#!/usr/bin/env python3
"""Branch protection as code (D-187): the rulesets in `.github/rulesets/` and
the repository's merge settings, applied with the GitHub CLI.

    scripts/rulesets.py --check [--repo OWNER/NAME]   compare GitHub with the files
    scripts/rulesets.py --apply [--repo OWNER/NAME]   create or update them
    scripts/rulesets.py --self-test                   the comparison, offline

`main-*.json` are rulesets, matched to GitHub's by `name`; `repository.json`
holds the merge settings (squash only, the title and description become the
commit). `--apply` needs `gh auth login` as a repository administrator, and
rulesets on a private repository need a plan that offers them. Whether the
required checks name real jobs is checked offline by `scripts/check_adr.py`.
Standard library only.
"""

import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
DIR = ROOT / ".github" / "rulesets"
REPO = "Crow-Cult/sagittarius"
SETTINGS = "repository.json"


def rulesets(directory=DIR):
    return {(r := json.loads(p.read_text()))["name"]: r for p in sorted(directory.glob("main-*.json"))}


def matches(want, have):
    """Whether GitHub's `have` holds `want`: every key of an object (GitHub adds
    ids, links and dates), and lists with the same members in any order."""
    if isinstance(want, dict):
        return isinstance(have, dict) and all(k in have and matches(v, have[k]) for k, v in want.items())
    if isinstance(want, list):
        if not isinstance(have, list) or len(want) != len(have):
            return False
        unused = list(have)
        for w in want:
            hit = next((h for h in unused if matches(w, h)), None)
            if hit is None:
                return False
            unused.remove(hit)
        return True
    return want == have


def differences(want, have, where=""):
    """Where GitHub's answer differs from the file, by key path."""
    if isinstance(want, dict) and isinstance(have, dict):
        out = []
        for key, value in want.items():
            if key not in have:
                out.append(f"{where}/{key}: missing (want {json.dumps(value)})")
            else:
                out += differences(value, have[key], f"{where}/{key}")
        return out
    if matches(want, have):
        return []
    return [f"{where or '/'}: want {json.dumps(want)}, found {json.dumps(have)}"]


def gh(*args, payload=None):
    result = subprocess.run(["gh", "api", *args] + (["--input", "-"] if payload is not None else []),
                            input=json.dumps(payload) if payload is not None else None,
                            capture_output=True, text=True)
    if result.returncode != 0:
        raise SystemExit(f"gh api {' '.join(args)}: {result.stderr.strip()}")
    return json.loads(result.stdout) if result.stdout.strip() else None


def live(repo):
    found = {}
    for summary in gh("--paginate", f"repos/{repo}/rulesets") or []:
        if summary.get("source_type", "Repository") == "Repository":
            found[summary["name"]] = gh(f"repos/{repo}/rulesets/{summary['id']}")
    return found


def check(repo):
    want = rulesets()
    have = live(repo)
    problems = []
    for name, ruleset in want.items():
        if name not in have:
            problems.append(f"ruleset `{name}`: not on GitHub")
        else:
            problems += [f"ruleset `{name}`{d}" for d in differences(ruleset, have[name])]
    settings = json.loads((DIR / SETTINGS).read_text())
    problems += [f"repository settings{d}" for d in differences(settings, gh(f"repos/{repo}"))]
    for p in problems:
        print(p)
    if not problems:
        print(f"{repo}: the rulesets {', '.join(sorted(want))} and the merge settings match .github/rulesets/")
    return 1 if problems else 0


def apply(repo):
    have = live(repo)
    for name, ruleset in rulesets().items():
        if name in have:
            gh("-X", "PUT", f"repos/{repo}/rulesets/{have[name]['id']}", payload=ruleset)
            print(f"updated ruleset `{name}`")
        else:
            gh("-X", "POST", f"repos/{repo}/rulesets", payload=ruleset)
            print(f"created ruleset `{name}`")
    gh("-X", "PATCH", f"repos/{repo}", payload=json.loads((DIR / SETTINGS).read_text()))
    print("updated the merge settings")
    return check(repo)


def self_test():
    want = rulesets()["main: checks"]
    returned = json.loads(json.dumps(want))
    returned.update(id=7, source="x/y", source_type="Repository", node_id="RRS_1", _links={})
    returned["rules"].reverse()
    checks = next(r for r in returned["rules"] if r["type"] == "required_status_checks")
    checks["parameters"]["required_status_checks"].reverse()

    def changed(edit):
        copy = json.loads(json.dumps(returned))
        edit(copy)
        return copy

    def rule(r, kind):
        return next(x for x in r["rules"] if x["type"] == kind)

    def drop_check(r):
        rule(r, "required_status_checks")["parameters"]["required_status_checks"].pop()

    def rename_check(r):
        rule(r, "required_status_checks")["parameters"]["required_status_checks"][0]["context"] += "!"

    def other_app(r):
        rule(r, "required_status_checks")["parameters"]["required_status_checks"][0]["integration_id"] = 1

    def merge_commits(r):
        rule(r, "pull_request")["parameters"]["allowed_merge_methods"] = ["merge", "squash"]

    def duplicated_check(r):
        listed = rule(r, "required_status_checks")["parameters"]["required_status_checks"]
        listed[0] = dict(listed[1])

    def extra_check(r):
        rule(r, "required_status_checks")["parameters"]["required_status_checks"].append({"context": "x"})

    cases = [
        ("same, reordered, with GitHub's own keys", returned, False),
        ("a check dropped", changed(drop_check), True),
        ("a check renamed", changed(rename_check), True),
        ("a check from another app", changed(other_app), True),
        ("a check added", changed(extra_check), True),
        ("a check twice in place of another", changed(duplicated_check), True),
        ("merge commits allowed", changed(merge_commits), True),
        ("linear history off", changed(lambda r: r["rules"].remove(rule(r, "required_linear_history"))), True),
        ("disabled", changed(lambda r: r.update(enforcement="evaluate")), True),
        ("a bypass added", changed(lambda r: r["bypass_actors"].append(
            {"actor_id": 5, "actor_type": "RepositoryRole", "bypass_mode": "always"})), True),
    ]
    failed = 0
    # Each member of GitHub's list answers one member of the file's, at most.
    if matches([{"type": "x"}, {"type": "x", "p": 1}], [{"type": "x", "p": 1}, {"type": "y"}]):
        failed += 1
        print("NOT AS EXPECTED: one returned rule matched two rules of the file")
    for name, have, differ in cases:
        found = differences(want, have)
        if bool(found) != differ:
            failed += 1
            print(f"NOT AS EXPECTED: {name}: {found or 'no differences'}")
    if failed:
        return 1
    print(f"self-test ok: {len(cases) + 1} cases")
    return 0


def main(argv):
    if argv == ["--self-test"]:
        return self_test()
    repo = REPO
    if len(argv) == 3 and argv[1] == "--repo":
        repo = argv[2]
    elif len(argv) != 1:
        argv = []
    if argv[:1] == ["--check"]:
        return check(repo)
    if argv[:1] == ["--apply"]:
        return apply(repo)
    print(__doc__)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
