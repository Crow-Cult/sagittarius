#!/usr/bin/env python3
"""Rewrites every file generated from the decision records (D-187):

- the index in docs/decisions.md (scripts/adr/index.py),
- docs/adr/enforcement.md (scripts/check_adr.py --report),
- .github/CODEOWNERS and the map in docs/overview.md (scripts/adr/team.py),

then runs every check of scripts/check_adr.py. Run it after adding or
changing a record, and after a conflict in any of these files: take either
side of the conflict, then run this. Standard library only.

    scripts/adr/regen.py
"""

import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
sys.path.insert(0, str(HERE.parent))
import adr  # noqa: E402
import check_adr  # noqa: E402
import index  # noqa: E402
import team  # noqa: E402


def main(argv):
    if argv:
        print(__doc__)
        return 2
    log = adr.ROOT / "docs" / "decisions.md"
    text = log.read_text()
    head, tail = index.current(text)
    records = adr.load_all()
    log.write_text(head + index.render(records) + tail)
    (adr.ROOT / team.CODEOWNERS).write_text(team.codeowners())
    doc = adr.ROOT / team.OVERVIEW
    doc.write_text(team.overview(doc.read_text(), records, check_adr.ALLOWED))
    print("regenerated docs/decisions.md, .github/CODEOWNERS and docs/overview.md")
    return check_adr.main(["--report"])


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
