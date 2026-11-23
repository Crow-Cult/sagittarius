#!/usr/bin/env python3
"""Advisory review of a change against the decisions it touches (E7.4, D-186).

    scripts/adr_review.py --base REF [--head REF] [--out FILE]
        review `git diff BASE...HEAD`; write the pull request comment
    scripts/adr_review.py --calibrate [--out FILE]
        run the labelled sample (tools/adr_review/cases.py) and write
        docs/adr/review-calibration.md with precision and recall
    scripts/adr_review.py --self-test
        check selection, budgets, verdicts and the sample with a stub model

The changed files select the accepted ADRs of kind `code` whose area owns a
changed file or whose `enforced_by` lies in a changed crate (D-179). For each,
the model sees only that ADR and the diff of the files it governs, twice: once
asked whether the change complies, once asked to find the code that breaks the
decision, with the two parts in the other order. A possible violation is
flagged only when both reviews say so; when they disagree, a person decides.
Advice only: never a required check.

Environment: ANTHROPIC_API_KEY and ADR_REVIEW_MODEL (no default: model IDs
change). At most 12 ADRs and about 60,000 input tokens per change; the rest
are listed as skipped. Files that look like keys, secrets or data
directories never reach the model. Standard library only.
"""

import argparse
import difflib
import json
import os
import re
import subprocess
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
sys.path.insert(0, str(HERE / "adr"))
sys.path.insert(0, str(ROOT / "tools" / "adr_review"))
import adr  # noqa: E402

API = "https://api.anthropic.com/v1/messages"
MAX_ADRS = 12
MAX_INPUT_TOKENS = 60_000
MAX_OUTPUT_TOKENS = 600
VERDICTS = ("compliant", "possible_violation", "cannot_tell")
SECRET = re.compile(r"(^|/)(\.env[^/]*|[^/]*\.(key|pem|p12|pfx)|keys?/|data/|[^/]*secret[^/]*|"
                    r"[^/]*credential[^/]*|id_(rsa|ed25519)[^/]*)", re.I)
CALIBRATION = Path("docs/adr/review-calibration.md")

SYSTEM = (
    "You review a code change against one architecture decision record (ADR) of the "
    "Sagittarius project. Judge only what the ADR's Decision section requires; ignore "
    "style. You see only the ADR and the diff of the files it governs, not the rest of "
    "the repository, so when the diff does not show enough to judge, say cannot_tell "
    "rather than guess. Answer with one JSON object and nothing else: "
    '{"verdict": "compliant" | "possible_violation" | "cannot_tell", '
    '"reason": "at most two sentences", "evidence": ["path:line", ...]}.'
)


def comply_prompt(record, diff):
    return (f"## The decision\n\n{record_text(record)}\n\n## The change\n\n```diff\n{diff}\n```\n\n"
            "Does this change comply with the decision? Say possible_violation only if lines "
            "the change adds or removes contradict the Decision section, and quote them as "
            "evidence.")


def attack_prompt(record, diff):
    return (f"## The change\n\n```diff\n{diff}\n```\n\n## The decision\n\n{record_text(record)}\n\n"
            "Find the lines in this change that would break the decision, if any. If you "
            "find them, answer possible_violation with them as evidence. If the change keeps "
            "to the decision or does not touch what it governs, answer compliant. If the diff "
            "does not show enough, answer cannot_tell.")


def record_text(record):
    m = record.meta
    return (f"{m['id']}: {m['title']}\n\n" + section(record.body, "## Decision") +
            "\n\nChecked by: " + ", ".join(m["enforced_by"]))


def section(body, heading):
    start = body.find("\n" + heading + "\n")
    if start < 0:
        return ""
    rest = body[start + len(heading) + 2:]
    end = rest.find("\n## ")
    return (rest if end < 0 else rest[:end]).strip()


def tokens(text):
    """A size estimate: about four characters per token."""
    return len(text) // 4 + 1


# --- selection ------------------------------------------------------------

def governed(record):
    """The crates and areas a record governs: its own area, and the crates
    and files its `enforced_by` names."""
    crates, paths = set(), set()
    for entry in record.meta["enforced_by"]:
        if entry == "review":
            continue
        if "::" in entry:
            crates.add(re.split(r"::|/", entry)[0])
        else:
            paths.add(entry)
            crate = adr.crate_of(entry)
            if crate:
                crates.add(crate)
    return crates, paths


def select(records, files):
    """(record, files it governs) for each candidate, best first, and the rest."""
    changed_crates = {adr.crate_of(f) for f in files} - {None}
    changed_areas = {adr.area_of(f) for f in files} - {None}
    ranked = []
    for r in records:
        m = r.meta
        if m["status"] != "accepted" or m["kind"] != "code":
            continue
        crates, paths = governed(r)
        score = (3 if paths & set(files) else 2 if crates & changed_crates
                 else 1 if m["area"] in changed_areas else 0)
        if score:
            mine = [f for f in files if adr.crate_of(f) in crates or f in paths
                    or adr.area_of(f) == m["area"]]
            ranked.append((-score, -r.number(), r, mine))
    ranked.sort(key=lambda x: (x[0], x[1]))
    return [(r, mine) for _, _, r, mine in ranked]


def split_diff(diff):
    """{path: its part of a unified git diff}."""
    parts, current, lines = {}, None, []
    for line in diff.split("\n"):
        if line.startswith("diff --git "):
            if current:
                parts[current] = "\n".join(lines)
            m = re.match(r"diff --git a/(\S+) b/(\S+)", line)
            current, lines = (m.group(2) if m else None), [line]
        elif current:
            lines.append(line)
    if current:
        parts[current] = "\n".join(lines)
    return parts


def plan(records, parts):
    """The reviews to run within the budgets, and what was skipped and why."""
    files = sorted(parts)
    safe = [f for f in files if not SECRET.search(f)]
    hidden = [f for f in files if SECRET.search(f)]
    runs, skipped, used = [], [], 0
    for record, mine in select(records, safe):
        diff = "\n".join(parts[f] for f in mine if f in parts)
        if not diff:
            continue
        cost = 2 * (tokens(SYSTEM) + tokens(comply_prompt(record, diff)))
        if len(runs) >= MAX_ADRS:
            skipped.append((record, f"over the limit of {MAX_ADRS} decisions"))
        elif used + cost > MAX_INPUT_TOKENS:
            skipped.append((record, f"over the input budget ({cost:,} more tokens)"))
        else:
            runs.append((record, diff))
            used += cost
    return runs, skipped, hidden, used


# --- the model ------------------------------------------------------------

def call_model(system, user, model, key):
    body = json.dumps({"model": model, "max_tokens": MAX_OUTPUT_TOKENS, "temperature": 0,
                       "system": system, "messages": [{"role": "user", "content": user}]}).encode()
    request = urllib.request.Request(API, data=body, method="POST", headers={
        "x-api-key": key, "anthropic-version": "2023-06-01", "content-type": "application/json"})
    for attempt in range(3):
        try:
            with urllib.request.urlopen(request, timeout=120) as response:
                data = json.loads(response.read())
            return "".join(b.get("text", "") for b in data.get("content", []))
        except urllib.error.HTTPError as e:
            if e.code in (429, 500, 502, 503, 529) and attempt < 2:
                time.sleep(5 * (attempt + 1))
                continue
            raise RuntimeError(f"the model API answered {e.code}") from None
    raise RuntimeError("the model API did not answer")


def parse_verdict(text):
    """(verdict, reason, evidence); anything unreadable is cannot_tell."""
    m = re.search(r"\{.*\}", text, re.S)
    try:
        data = json.loads(m.group(0)) if m else {}
    except json.JSONDecodeError:
        data = {}
    verdict = data.get("verdict")
    if verdict not in VERDICTS:
        return "cannot_tell", "the answer could not be read", []
    evidence = [str(e) for e in data.get("evidence", []) if isinstance(e, (str, int))][:5]
    return verdict, str(data.get("reason", ""))[:400], evidence


def combine(first, second):
    """D-186: flag only when both reviews find a violation."""
    pair = {first, second}
    if pair == {"possible_violation"}:
        return "possible violation"
    if pair == {"compliant"}:
        return "compliant"
    if "possible_violation" in pair:
        return "reviews disagree: a person decides"
    return "cannot tell"


def review(record, diff, ask):
    a = parse_verdict(ask(SYSTEM, comply_prompt(record, diff)))
    b = parse_verdict(ask(SYSTEM, attack_prompt(record, diff)))
    return combine(a[0], b[0]), a, b


def model_caller():
    key, model = os.environ.get("ANTHROPIC_API_KEY"), os.environ.get("ADR_REVIEW_MODEL")
    if not key or not model:
        return None
    return lambda system, user: call_model(system, user, model, key)


# --- the comment ----------------------------------------------------------

def comment(results, skipped, hidden, used, note=None):
    lines = ["## Advisory ADR review (D-186)", "",
             "Advice from a model, not a required check. It saw only each decision and the "
             "diff of the files that decision governs.", ""]
    if note:
        lines += [note, ""]
    if results:
        lines += ["| Decision | Result | First review | Second review |", "| --- | --- | --- | --- |"]
        for record, result, a, b in results:
            mark = "**" if result != "compliant" else ""
            lines.append(f"| [{record.id}](docs/adr/{record.path.name}) {record.meta['title']} | "
                         f"{mark}{result}{mark} | {cell(a)} | {cell(b)} |")
    else:
        lines.append("No accepted code decision governs the changed files.")
    if skipped:
        lines += ["", "Not reviewed: " + "; ".join(f"{r.id} ({why})" for r, why in skipped) + "."]
    if hidden:
        lines += ["", f"Not shown to the model (keys, secrets or data): {', '.join(hidden)}."]
    lines += ["", f"About {used:,} input tokens."]
    return "\n".join(lines) + "\n"


def cell(answer):
    verdict, reason, evidence = answer
    text = f"{verdict}: {reason}" + (f" ({', '.join(evidence)})" if evidence else "")
    return text.replace("|", "\\|").replace("\n", " ")


def run_review(base, head):
    diff = subprocess.run(["git", "diff", "--unified=6", f"{base}...{head}"], cwd=ROOT,
                          capture_output=True, text=True, check=True).stdout
    records = adr.load_all()
    runs, skipped, hidden, used = plan(records, split_diff(diff))
    ask = model_caller()
    if ask is None:
        return comment([], [(r, "no model configured") for r, _ in runs] + skipped, hidden, 0,
                       "ANTHROPIC_API_KEY or ADR_REVIEW_MODEL is not set; nothing was reviewed.")
    results = []
    for record, part in runs:
        result, a, b = review(record, part, ask)
        results.append((record, result, a, b))
    return comment(results, skipped, hidden, used)


# --- calibration ----------------------------------------------------------

def case_diff(case, root=ROOT):
    path = root / case["file"]
    text = path.read_text()
    edits = [(case["old"], case["new"])] + ([case["also"]] if "also" in case else [])
    changed = text
    for old, new in edits:
        if changed.count(old) != 1:
            raise ValueError(f"{case['name']}: the text to change is not once in {case['file']}")
        changed = changed.replace(old, new)
    lines = difflib.unified_diff(text.splitlines(), changed.splitlines(),
                                 f"a/{case['file']}", f"b/{case['file']}", n=6, lineterm="")
    return f"diff --git a/{case['file']} b/{case['file']}\n" + "\n".join(lines)


def calibrate(ask, cases, records):
    by_id = {r.id: r for r in records}
    rows = []
    for case in cases:
        record = by_id[case["adr"]]
        result, a, b = review(record, case_diff(case), ask)
        rows.append((case, result, a, b))
    return rows


def metrics(rows, decide):
    tp = sum(1 for c, *rest in rows if decide(*rest) and c["label"] == "violation")
    fp = sum(1 for c, *rest in rows if decide(*rest) and c["label"] != "violation")
    fn = sum(1 for c, *rest in rows if not decide(*rest) and c["label"] == "violation")
    precision = tp / (tp + fp) if tp + fp else None
    recall = tp / (tp + fn) if tp + fn else None
    return tp, fp, fn, precision, recall


def pct(x):
    return "–" if x is None else f"{100 * x:.0f} %"


def calibration_report(rows, model):
    both = metrics(rows, lambda result, a, b: result == "possible violation")
    first = metrics(rows, lambda result, a, b: a[0] == "possible_violation")
    second = metrics(rows, lambda result, a, b: b[0] == "possible_violation")
    to_person = sum(1 for _, result, *_ in rows if result.startswith("reviews disagree"))
    unsure = sum(1 for _, result, *_ in rows if result == "cannot tell")
    violations = sum(1 for c, *_ in rows if c["label"] == "violation")
    lines = [
        "# Advisory ADR review: calibration",
        "",
        f"Generated by `scripts/adr_review.py --calibrate` with model `{model}` on the "
        f"labelled sample in `tools/adr_review/cases.py`: {len(rows)} changes, "
        f"{violations} that break their decision (negative controls run as mutants, or a fix "
        f"reverted) and {len(rows) - violations} that keep to it (renames, comments, logging and "
        "rewrites that compute the same thing). A change is flagged when both reviews find a "
        "violation (D-186).",
        "",
        "| Rule | Flagged | True | False | Missed | Precision | Recall |",
        "| --- | --- | --- | --- | --- | --- | --- |",
    ]
    for name, (tp, fp, fn, p, r) in (("both reviews agree (used)", both),
                                     ("first review alone", first), ("second review alone", second)):
        lines.append(f"| {name} | {tp + fp} | {tp} | {fp} | {fn} | {pct(p)} | {pct(r)} |")
    lines += ["", f"Sent to a person (the reviews disagree): {to_person}. Cannot tell: {unsure}.",
              "", "| Case | Decision | Label | Result | First | Second |",
              "| --- | --- | --- | --- | --- | --- |"]
    for case, result, a, b in rows:
        lines.append(f"| {case['name']} | {case['adr']} | {case['label']} | {result} | "
                     f"{a[0]} | {b[0]} |")
    return "\n".join(lines) + "\n"


# --- self-test ------------------------------------------------------------

def self_test():
    from cases import CASES
    records = adr.load_all()
    by_id = {r.id: r for r in records}
    failures = []

    def expect(cond, what):
        if not cond:
            failures.append(what)

    # Selection: a change to the reducer reaches D-178 and the C1 rule.
    picked = [r.id for r, _ in select(records, ["crates/consensus/src/reducer.rs"])]
    expect("D-178" in picked and "D-46" in picked, f"reducer selection: {picked[:12]}")
    expect(all(by_id[i].meta["kind"] == "code" and by_id[i].meta["status"] == "accepted"
               for i in picked), "only accepted code decisions")
    expect(select(records, ["docs/planning.md"]) == [], "process docs select no code decision")
    # A change to a file a record names comes first.
    first = select(records, ["scripts/devnet.py", "crates/consensus/src/reducer.rs"])[0][0]
    expect("scripts/devnet.py" in first.meta["enforced_by"], f"direct match first: {first.id}")
    # Budgets and secrets.
    parts = {f"crates/consensus/src/f{i}.rs": "diff --git a/x b/x\n+" + "x" * 20_000 for i in range(3)}
    parts["crates/node/keys/consensus.key"] = "diff --git a/k b/k\n+secret"
    runs, skipped, hidden, used = plan(records, parts)
    expect(hidden == ["crates/node/keys/consensus.key"], f"hidden: {hidden}")
    expect(used <= MAX_INPUT_TOKENS and skipped, f"budget: used {used}, skipped {len(skipped)}")
    expect(all("secret" not in d for _, d in runs), "secrets never reach a prompt")
    many = {f"crates/{c}/src/lib.rs": "diff --git a/x b/x\n+y" for c in
            ("consensus", "types", "safety", "node", "mempool", "orderbook")}
    runs, skipped, _, _ = plan(records, many)
    expect(len(runs) == MAX_ADRS and skipped, f"at most {MAX_ADRS} decisions: {len(runs)}")
    # Verdicts.
    expect(combine("possible_violation", "possible_violation") == "possible violation", "both")
    expect(combine("possible_violation", "compliant").startswith("reviews disagree"), "disagree")
    expect(combine("compliant", "cannot_tell") == "cannot tell", "unsure")
    expect(parse_verdict('ok {"verdict": "compliant", "reason": "r"} done')[0] == "compliant", "parse")
    expect(parse_verdict("no json")[0] == "cannot_tell", "unreadable")
    expect(parse_verdict('{"verdict": "fine"}')[0] == "cannot_tell", "unknown verdict")
    # The sample applies to the current tree, and every case names an
    # accepted code decision.
    for case in CASES:
        try:
            diff = case_diff(case)
            expect(diff.count("\n-") + diff.count("\n+") > 2, f"{case['name']}: empty diff")
        except ValueError as e:
            failures.append(str(e))
        record = by_id.get(case["adr"])
        expect(record is not None and record.meta["status"] == "accepted"
               and record.meta["kind"] == "code", f"{case['name']}: {case['adr']}")
    labels = [c["label"] for c in CASES]
    expect(labels.count("violation") >= 10 and labels.count("compliant") >= 10, "sample balance")
    # Calibration arithmetic with a stub that flags every removal.
    def stub(system, user):
        flagged = "\n-" in user.split("## The decision")[0] + user.split("## The change")[-1]
        verdict = "possible_violation" if flagged else "compliant"
        return json.dumps({"verdict": verdict, "reason": "stub", "evidence": []})
    rows = calibrate(stub, CASES, records)
    tp, fp, fn, p, r = metrics(rows, lambda result, a, b: result == "possible violation")
    expect(tp + fn == labels.count("violation"), "every violation counted")
    expect("| both reviews agree (used) |" in calibration_report(rows, "stub"), "report")
    text = comment([(by_id["D-178"], "compliant", ("compliant", "r", []), ("compliant", "r", []))],
                   [], [], 10)
    expect("not a required check" in text and "D-178" in text, "comment")
    for f in failures:
        print(f"FAILED: {f}")
    if failures:
        return 1
    print(f"self-test ok: selection, budgets, secrets, verdicts, {len(CASES)} sample cases "
          f"(stub precision {pct(p)}, recall {pct(r)})")
    return 0


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--base")
    mode.add_argument("--calibrate", action="store_true")
    mode.add_argument("--self-test", action="store_true")
    parser.add_argument("--head", default="HEAD")
    parser.add_argument("--out")
    args = parser.parse_args(argv)
    if args.self_test:
        return self_test()
    if args.calibrate:
        from cases import CASES
        ask = model_caller()
        if ask is None:
            print("set ANTHROPIC_API_KEY and ADR_REVIEW_MODEL to calibrate")
            return 2
        rows = calibrate(ask, CASES, adr.load_all())
        out = ROOT / (args.out or CALIBRATION)
        out.write_text(calibration_report(rows, os.environ["ADR_REVIEW_MODEL"]))
        print(f"wrote {out.relative_to(ROOT)}")
        return 0
    text = run_review(args.base, args.head)
    if args.out:
        Path(args.out).write_text(text)
    else:
        print(text)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
