"""Architecture decision records (D-179): the front matter subset, and loading.

An ADR is `docs/adr/D-xx-<slug>.md`. Its front matter is a YAML subset read
here with the standard library only: the file starts with `---`, the block
ends with `---`, and between them come exactly the keys of `KEYS`, in that
order, one per line. A value is plain text without quotes, comments or line
breaks; a list is inline (`[a, b]`, `[]`) or a key line followed by lines
`  - item`. Anything else is refused.
"""

import re
from dataclasses import dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
ADR_DIR = ROOT / "docs" / "adr"

KEYS = (
    "id", "title", "status", "date", "deciders", "area", "kind",
    "refines", "supersedes", "superseded_by", "enforced_by",
)
LISTS = {"deciders", "refines", "supersedes", "superseded_by", "enforced_by"}
STATUSES = ("proposed", "accepted", "rejected", "superseded", "deprecated")
KINDS = ("code", "intent", "infrastructure")
AREAS = (
    "protocol", "consensus", "safety", "pacemaker", "crypto", "types", "storage",
    "network", "mempool", "execution", "orderbook", "node", "simulator", "tooling",
    "process", "web",
)
ID = re.compile(r"^D-\d{2,3}$")
DATE = re.compile(r"^\d{4}-\d{2}-\d{2}$")
ITEM = re.compile(r"^  - (\S.*)$")
FORBIDDEN = re.compile(r"""^["']|\s#|^#""")


class FrontMatterError(ValueError):
    pass


@dataclass
class Adr:
    path: Path
    meta: dict
    body: str
    line_of: dict = field(default_factory=dict)

    @property
    def id(self):
        return self.meta["id"]

    def number(self):
        return int(self.meta["id"][2:])


def _scalar(key, raw, line):
    value = raw.strip()
    if value != raw or not value:
        raise FrontMatterError(f"line {line}: `{key}` needs a value without surrounding spaces")
    if FORBIDDEN.search(value):
        raise FrontMatterError(f"line {line}: `{key}`: no quotes or comments")
    return value


def _inline_list(key, raw, line):
    if not (raw.startswith("[") and raw.endswith("]")):
        raise FrontMatterError(f"line {line}: `{key}` is a list: `[a, b]`, `[]` or `- item` lines")
    inner = raw[1:-1]
    if not inner:
        return []
    if inner != inner.strip():
        raise FrontMatterError(f"line {line}: `{key}`: no spaces inside the brackets")
    items = inner.split(", ")
    for item in items:
        _scalar(key, item, line)
        if "," in item or "[" in item or "]" in item:
            raise FrontMatterError(f"line {line}: `{key}`: items are separated by `, `")
    return items


def parse(text):
    """(meta, body, line of each key), or FrontMatterError."""
    lines = text.split("\n")
    if not lines or lines[0] != "---":
        raise FrontMatterError("line 1: the file must start with `---`")
    try:
        end = lines.index("---", 1)
    except ValueError:
        raise FrontMatterError("the front matter is not closed by `---`") from None
    meta, line_of = {}, {}
    i = 1
    expected = iter(KEYS)
    while i < end:
        line = lines[i]
        number = i + 1
        if ITEM.match(line):
            raise FrontMatterError(f"line {number}: a list item without its key")
        if ": " not in line and not line.endswith(":"):
            raise FrontMatterError(f"line {number}: expected `key: value`")
        key, _, raw = line.partition(":")
        raw = raw[1:] if raw.startswith(" ") else raw
        want = next(expected, None)
        if key != want:
            raise FrontMatterError(f"line {number}: expected key `{want}`, found `{key}`")
        line_of[key] = number
        if key in LISTS:
            if raw == "":
                items = []
                while i + 1 < end and ITEM.match(lines[i + 1]):
                    i += 1
                    items.append(_scalar(key, ITEM.match(lines[i]).group(1), i + 1))
                if not items:
                    raise FrontMatterError(f"line {number}: `{key}:` needs `- item` lines, or `[]`")
                meta[key] = items
            else:
                meta[key] = _inline_list(key, raw, number)
        else:
            if raw == "":
                raise FrontMatterError(f"line {number}: `{key}` needs a value")
            meta[key] = _scalar(key, raw, number)
        i += 1
    missing = [k for k in KEYS if k not in meta]
    if missing:
        raise FrontMatterError(f"missing keys: {', '.join(missing)}")
    return meta, "\n".join(lines[end + 1:]), line_of


def render(meta):
    """The front matter block for `meta`, in the canonical layout."""
    out = ["---"]
    for key in KEYS:
        value = meta[key]
        if key in LISTS:
            if key == "enforced_by" and value:
                out.append(f"{key}:")
                out.extend(f"  - {item}" for item in value)
            else:
                out.append(f"{key}: [{', '.join(value)}]")
        else:
            out.append(f"{key}: {value}")
    out.append("---")
    return "\n".join(out) + "\n"


def load(path):
    meta, body, line_of = parse(Path(path).read_text())
    return Adr(Path(path), meta, body, line_of)


def adr_files(directory=ADR_DIR):
    """Every ADR file: `D-xx-*.md`, in number order."""
    files = [p for p in Path(directory).glob("D-*.md") if re.match(r"^D-\d+-", p.name)]
    return sorted(files, key=lambda p: int(p.name.split("-")[1]))


def load_all(directory=ADR_DIR):
    return [load(p) for p in adr_files(directory)]


def slug(title, limit=60):
    words = re.sub(r"[^a-z0-9]+", " ", title.lower()).split()
    out = ""
    for word in words:
        candidate = f"{out}-{word}" if out else word
        if len(candidate) > limit:
            break
        out = candidate
    return out or "decision"
