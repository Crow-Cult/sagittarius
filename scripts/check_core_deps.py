#!/usr/bin/env python3
"""Fails if a core crate depends, directly or transitively, on an I/O crate.

Core crates hold consensus logic, which must stay deterministic: no network,
storage, async runtime, clock, or randomness source may be linked into them.
Only normal dependencies count, resolved with each crate's real features
(`cargo tree`, all targets); dev-dependencies such as proptest are allowed.

    scripts/check_core_deps.py              check the workspace
    scripts/check_core_deps.py --self-test  confirm a violation is detected
"""

import json
import re
import subprocess
import sys

CORE_CRATES = [
    "sagittarius-types",
    "sagittarius-crypto",
    "sagittarius-safety",
    "sagittarius-pacemaker",
    "sagittarius-consensus",
    "sagittarius-execution",
    "sagittarius-mempool",
    "sagittarius-orderbook",
]

DENIED = {
    "async-std",
    "axum",
    "getrandom",
    "hyper",
    "mio",
    "rand",
    "redb",
    "reqwest",
    "rocksdb",
    "rusqlite",
    "sled",
    "smol",
    "socket2",
    "tokio",
}

LINE = re.compile(r"^(\d+)(\S+) v\S+")


def violations(crate, tree):
    """Returns (denied crate, path) pairs from `cargo tree --prefix depth` output."""
    found = []
    path = []
    for line in tree.splitlines():
        match = LINE.match(line)
        if not match:
            continue
        depth, name = int(match.group(1)), match.group(2)
        del path[depth:]
        path.append(name)
        if depth > 0 and name in DENIED:
            found.append((name, " -> ".join(path)))
    if not path or path[0] != crate:
        raise ValueError(f"unexpected cargo tree output for {crate}")
    return found


def cargo(*args):
    return subprocess.run(
        ["cargo", *args], check=True, capture_output=True, text=True
    ).stdout


def workspace_core_crates():
    metadata = json.loads(cargo("metadata", "--format-version", "1", "--no-deps"))
    members = {p["name"] for p in metadata["packages"]}
    return [crate for crate in CORE_CRATES if crate in members]


SYNTHETIC_TREE = """\
0sagittarius-types v0.1.0 (/workspace/crates/types)
1helper v1.0.0
2tokio v1.40.0
3mio v1.0.0
1cfg-if v1.0.0
"""


def main():
    if sys.argv[1:] == ["--self-test"]:
        found = violations("sagittarius-types", SYNTHETIC_TREE)
        expected = [
            ("tokio", "sagittarius-types -> helper -> tokio"),
            ("mio", "sagittarius-types -> helper -> tokio -> mio"),
        ]
        if found != expected:
            print(f"self-test failed: expected {expected}, got {found}", file=sys.stderr)
            return 1
        print("self-test ok: transitive tokio and mio detected")
        return 0
    if sys.argv[1:]:
        print(__doc__, file=sys.stderr)
        return 2

    crates = workspace_core_crates()
    failed = False
    for crate in crates:
        tree = cargo(
            "tree", "--locked", "-p", crate, "-e", "normal", "--target", "all",
            "--prefix", "depth", "--format", "{p}",
        )
        for denied, path in violations(crate, tree):
            print(f"error: {crate} depends on {denied}: {path}", file=sys.stderr)
            failed = True
    if not failed:
        print(f"ok: {', '.join(crates)} have no I/O dependencies")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
