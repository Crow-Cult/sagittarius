#!/usr/bin/env python3
"""Fails if docs/verification.md cites a test that does not exist.

Every backticked reference whose last segment names a test is checked:
`crate::module::test`, `crate/file::test`, `crate::module::tests::test`, and
bare test names (four or more words) in the same cell. A path must also lead
to the file that holds the test: each of its segments names a directory or
file on the way (`tests`, `src`, `mod` and `lib` aside). A test is a function
under a `#[test]` or `#[tokio::test]` attribute, inside or outside a
`proptest!` block, anywhere under `crates/`. A bare name may instead name a
test vector, a line of a `crates/*/tests/vectors/*.txt` file. Agreed in the verification
review of 2026-11-10; part of every routine verification run.

    scripts/check_verification.py                 check docs/verification.md
    scripts/check_verification.py PATH            check another file
    scripts/check_verification.py --self-test     confirm missing and misplaced tests are caught
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ATTRIBUTE = re.compile(r"#\[(?:tokio::)?test(?:\([^)]*\))?\]")
FN = re.compile(r"\bfn\s+([a-z_][a-z0-9_]*)\s*[<(]")
SPAN = re.compile(r"`([^`\n]+)`")
SNAKE = re.compile(r"^[a-z][a-z0-9]*(?:_[a-z0-9]+)+$")


SKIPPED = {"tests", "test", "src", "mod", "lib"}


def tests_in(root):
    """Every test function under `root`/crates: name -> the path segments of
    each file that defines one by that name."""
    names = {}
    crates = root / "crates"
    for path in crates.rglob("*.rs"):
        text = path.read_text()
        parts = path.relative_to(crates).with_suffix("").parts
        segments = frozenset(p for p in parts if p not in SKIPPED)
        for match in ATTRIBUTE.finditer(text):
            fn = FN.search(text, match.end())
            if fn:
                names.setdefault(fn.group(1), set()).add(segments)
    return names


def vectors_in(root):
    """Names of every test vector under `root`/crates."""
    names = set()
    for path in (root / "crates").glob("*/tests/vectors/*.txt"):
        for line in path.read_text().splitlines():
            if line and not line.startswith("#"):
                names.add(line.split()[0])
    return names


def found(span, name, tests, vectors):
    """Whether the span names an existing test (in the file its path leads
    to) or, when bare, a vector."""
    if span == name and name in vectors:
        return True
    wanted = [
        s.removeprefix("sagittarius_")
        for s in re.split(r"::|/", span)[:-1]
        if s not in SKIPPED
    ]
    return any(
        all(s in segments for s in wanted) for segments in tests.get(name, ())
    )


def cited(text):
    """(line number, span, test name) for every span that names a test."""
    found = []
    for number, line in enumerate(text.splitlines(), 1):
        for span in SPAN.findall(line):
            if " " in span or "(" in span:
                continue
            if "::" in span:
                segments = span.split("::")
                # Paths through a type (`CertVerifier::vouch_parent`) name
                # code, not tests; `tests` alone names a module.
                if any(s[:1].isupper() for s in segments):
                    continue
                name = segments[-1]
                if name in ("tests", "test") or not SNAKE.match(name):
                    continue
                found.append((number, span, name))
            elif SNAKE.match(span) and span.count("_") >= 3:
                found.append((number, span, span))
    return found


# Bare snake_case spans that name neither a test nor a vector: metrics.
NOT_TESTS = {
    "sagittarius_signature_checks_total",
}


def check(doc, tests, vectors):
    return [
        (number, span)
        for number, span, name in cited(doc)
        if span not in NOT_TESTS and not found(span, name, tests, vectors)
    ]


def main():
    args = sys.argv[1:]
    tests, vectors = tests_in(ROOT), vectors_in(ROOT)
    if args == ["--self-test"]:
        missing = "consensus/reducer::this_test_does_not_exist_anywhere"
        misplaced = "mempool/tests/mempool::votes_beyond_the_window_are_not_kept"
        present = "consensus/tests/reducer::votes_beyond_the_window_are_not_kept"
        doc = f"| `{missing}` | `{misplaced}` | `{present}` | `leader_indices_v1_v32` |\n"
        if check(doc, tests, vectors) != [(1, missing), (1, misplaced)]:
            print("self-test failed: a missing or misplaced test was not reported")
            return 1
        print("self-test ok")
        return 0
    path = Path(args[0]) if args else ROOT / "docs" / "verification.md"
    doc = path.read_text()
    missing = check(doc, tests, vectors)
    for number, span in missing:
        print(f"{path.name}:{number}: no test named `{span}`")
    if missing:
        return 1
    print(f"ok: {len(cited(doc))} test references in {path.name}, {len(tests)} tests")
    return 0


if __name__ == "__main__":
    sys.exit(main())
