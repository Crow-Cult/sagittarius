#!/usr/bin/env python3
"""E7.2: writes one ADR per row of the decision log, keeping its number.

    scripts/adr/migrate.py            write docs/adr/D-xx-<slug>.md for D-01 to D-178
    scripts/adr/migrate.py --check    the round trip: every row's text is in its file

The decision column becomes the Decision section and the consequence column
the Consequences section, word for word (table escapes undone). Area, kind,
`enforced_by`, dates and the links the text states in words come from
`migration_data.py`; `refines` also reads "refines D-xx" and the IDs in the
decision's leading parenthesis. Standard library only.
"""

import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import adr  # noqa: E402
import migration_data as data  # noqa: E402

LOG = adr.ROOT / "docs" / "decisions.md"
ROW = re.compile(r"^\| (D-\d{2,3}) \| (.*?) \| (.*) \|$")
REF = re.compile(r"\bD-(\d{2,3})\b")
OPTION = re.compile(r"[^.;]*\b(rather than|instead of|was tried|were tried|dropped|over a|not chosen)\b[^.;]*[.;]?", re.I)
LAST_ROW = 178


def rows(text):
    out = []
    for line in text.split("\n"):
        m = ROW.match(line)
        if m and int(m.group(1)[2:]) <= LAST_ROW:
            out.append((m.group(1), unescape(m.group(2)), unescape(m.group(3))))
    return out


def unescape(cell):
    return cell.replace("\\|", "|")


def in_range(table, n):
    for lo, hi, value in table:
        if lo <= n <= hi:
            return value
    raise KeyError(n)


def ident(n):
    return f"D-{n:02d}"


def clause(text, limit=90):
    """The first clause of `text`, at most `limit` characters, brackets balanced."""
    cut = re.split(r"(?<=[^.])[.;] ", text)[0].rstrip(".;")
    if len(cut) > limit:
        window = cut[:limit]
        at = max(window.rfind(", "), window.rfind(" ("))
        cut = window[:at] if at > limit // 2 else window.rsplit(" ", 1)[0]
    while cut.count("(") > cut.count(")"):
        cut = cut[:cut.rfind("(")].rstrip(" ,")
    while cut.count("{") > cut.count("}"):
        cut = cut[:cut.rfind("{")].rstrip(" ,")
    return cut.strip()


def title_of(decision):
    text = decision.replace("`", "").replace("\\", "")
    if ": " in text[:110]:
        head, rest = text.split(": ", 1)
        head = re.sub(r"\s*\([^()]*\)\s*$", "", head).strip()
        if len(head) < 30:
            return f"{head}: {clause(rest, 90 - len(head))}"
        return clause(head)
    return clause(text)


def refines(n, decision):
    found = set()
    for m in re.finditer(r"\b(?:refines|extends)\s+((?:D-\d{2,3}(?:[^;:)|]*?))+)(?=[;:)]|$)", decision):
        found.update(int(x) for x in REF.findall(m.group(1)))
    lead = re.match(r"^[^(:]{0,80}\(([^)]*)\)", decision)
    if lead:
        found.update(int(x) for x in REF.findall(lead.group(1)))
    found.update(data.EXTRA_REFINES.get(n, []))
    found -= set(data.NOT_REFINES.get(n, []))
    found -= set(data.SUPERSEDED.keys()) & {old for old, new in data.SUPERSEDED.items() if new == n}
    found.discard(n)
    return sorted(x for x in found if x < n)


def options(consequence, decision):
    picked = [m.group(0).strip() for m in OPTION.finditer(decision + " " + consequence)]
    if not picked:
        return "Not recorded when decided."
    lines = "\n".join(f"- {p}" for p in picked)
    return f"Only what the log's own text states:\n\n{lines}"


def confirmation(enforced):
    if enforced == ["review"]:
        return ("Review: no test, script or model checks this decision yet; a "
                "reviewer checks changes against the Decision above.")
    lines = "\n".join(f"- `{e}`" for e in enforced)
    return f"Checked by:\n\n{lines}"


def build(n, decision, consequence):
    area, kind, enforced = data.RECORDS[n]
    superseded_by = [ident(data.SUPERSEDED[n])] if n in data.SUPERSEDED else []
    supersedes = [ident(old) for old, new in sorted(data.SUPERSEDED.items()) if new == n]
    meta = {
        "id": ident(n),
        "title": title_of(decision),
        "status": "superseded" if superseded_by else "accepted",
        "date": in_range(data.DATES, n),
        "deciders": ["maintainer"],
        "area": area,
        "kind": kind,
        "refines": [ident(x) for x in refines(n, decision)],
        "supersedes": supersedes,
        "superseded_by": superseded_by,
        "enforced_by": enforced,
    }
    links = []
    if meta["refines"]:
        links.append("It refines " + ", ".join(f"[{r}]({path_of(r)})" for r in meta["refines"]) + ".")
    if supersedes:
        links.append("It supersedes " + ", ".join(f"[{r}]({path_of(r)})" for r in supersedes) + ".")
    if superseded_by:
        links.append("It is superseded by " + ", ".join(f"[{r}]({path_of(r)})" for r in superseded_by) + ".")
    context = (f"Recorded in the [decision log](../decisions.md) on {meta['date']}, "
               f"from {in_range(data.ORIGINS, n)}. Migrated in E7.2 (D-179): the "
               f"decision and consequence are the log's text, unchanged.")
    if links:
        context += " " + " ".join(links)
    body = (f"\n# {meta['id']}: {meta['title']}\n\n"
            f"## Context and problem\n\n{context}\n\n"
            f"## Options considered\n\n{options(consequence, decision)}\n\n"
            f"## Decision\n\n{decision}\n\n"
            f"## Consequences\n\n{consequence}\n\n"
            f"## Confirmation\n\n{confirmation(enforced)}\n")
    return meta, adr.render(meta) + body


PATHS = {}


def path_of(id_):
    return PATHS.get(id_, f"{id_}.md")


def main(argv):
    check = argv == ["--check"]
    if argv and not check:
        print(__doc__)
        return 2
    table = rows(LOG.read_text()) if not check else None
    if check:
        return round_trip()
    if len(table) != LAST_ROW or [r[0] for r in table] != [ident(n) for n in range(1, LAST_ROW + 1)]:
        print(f"expected D-01 to D-{LAST_ROW} in order, found {len(table)} rows")
        return 1
    for n, (_, decision, _) in enumerate(table, 1):
        PATHS[ident(n)] = f"{ident(n)}-{adr.slug(title_of(decision))}.md"
    for n, (_, decision, consequence) in enumerate(table, 1):
        _, text = build(n, decision, consequence)
        (adr.ADR_DIR / PATHS[ident(n)]).write_text(text)
    print(f"wrote {len(table)} records to {adr.ADR_DIR.relative_to(adr.ROOT)}")
    for n, note in sorted(data.REVIEW.items()):
        print(f"review {ident(n)}: {note}")
    gaps = [ident(n) for n, (_, kind, enf) in sorted(data.RECORDS.items())
            if kind == "code" and enf == ["review"] and n not in data.SUPERSEDED]
    print(f"code decisions enforced by review only: {', '.join(gaps) or 'none'}")
    return 0


def round_trip():
    """Every row's decision and consequence appear verbatim in its file, as
    the decision log held them before the index replaced the tables
    (`git show` of that version is the source when the log no longer has
    the rows)."""
    source = LOG.read_text()
    table = rows(source)
    if not table:
        print("the log holds no rows any more; run the check against the pre-migration log:")
        print("  git show <commit>:docs/decisions.md > /tmp/log.md && LOG=/tmp/log.md scripts/adr/migrate.py --check")
        return 1
    files = {p.name.split("-")[0] + "-" + p.name.split("-")[1]: p for p in adr.adr_files()}
    missing = []
    for id_, decision, consequence in table:
        path = files.get(id_)
        text = path.read_text() if path else ""
        for part, name in ((decision, "decision"), (consequence, "consequence")):
            if part not in text:
                missing.append(f"{id_}: {name} not found verbatim")
    for line in missing:
        print(line)
    print(f"round trip: {len(table) - len({m.split(':')[0] for m in missing})} of {len(table)} records hold their row")
    return 1 if missing else 0


if __name__ == "__main__":
    import os
    if os.environ.get("LOG"):
        LOG = Path(os.environ["LOG"])
    sys.exit(main(sys.argv[1:]))
